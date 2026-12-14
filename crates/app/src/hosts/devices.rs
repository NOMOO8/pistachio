//! Other devices: which saved SSH host a server in pi's `models.json` runs on, and whether the
//! device can be reached over SSH (rather than whether a model server on it answers).
//!
//! A server's address and a host's name are the same device when they are the same name, or
//! when they resolve to a common address (`192.168.1.89` and `spark.local`). Everything here
//! blocks (`ssh -G`, name lookups, a connection): call it on the background executor.

use std::collections::HashSet;
use std::net::{IpAddr, ToSocketAddrs as _};

use pi_config::ProviderInfo;
use pi_config::server::{self, Location};
use remote::{HostId, SavedHost, Ssh, Target};

/// A device one has: a saved SSH host, the servers of pi's `models.json` on it, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// What it is called: the provider's name when one runs there, else the host's.
    pub label: String,
    /// The saved SSH host it is, which models can be deployed through.
    pub host: Option<HostId>,
    /// The saved host's name, when it differs from `label`.
    pub host_label: Option<String>,
    /// The device's address in the servers' addresses (else the host's name), which a model
    /// deployed there is reached at.
    pub address: String,
    /// The provider in `models.json` whose servers run there.
    pub provider: Option<String>,
}

/// What a saved host is, after its name: its host's name or that it is over SSH, and its
/// address.
pub fn host_detail(device: &Device) -> String {
    match (&device.host_label, &device.host) {
        (Some(host), _) => format!("{host} · {}", device.address),
        (None, Some(_)) => format!("SSH · {}", device.address),
        (None, None) => device.address.clone(),
    }
}

/// The addresses of a provider's servers: its own and its models'.
pub fn addresses(provider: &ProviderInfo) -> Vec<String> {
    let mut urls: Vec<String> = provider
        .base_url
        .iter()
        .chain(
            provider
                .models
                .iter()
                .filter_map(|model| model.base_url.as_ref()),
        )
        .cloned()
        .collect();
    urls.dedup();
    urls
}

/// The host of the provider's servers, when they run on another device.
pub fn other_device_of(provider: &ProviderInfo) -> Option<String> {
    if provider.built_in().is_some() {
        return None;
    }
    let url = addresses(provider).into_iter().next()?;
    (server::location(&url) == Location::OtherDevice).then(|| server::host_of(&url).to_owned())
}

/// The IP addresses `name` resolves to (itself when it is one).
fn ips(name: &str) -> HashSet<IpAddr> {
    if let Ok(ip) = name.parse::<IpAddr>() {
        return HashSet::from([ip]);
    }
    (name, 0).to_socket_addrs().map_or_else(
        |_| HashSet::new(),
        |addrs| addrs.map(|addr| addr.ip()).collect(),
    )
}

/// Whether two names are of one device: the same name, or a common address.
fn same(a: &str, b: &str, a_ips: &HashSet<IpAddr>, b_ips: &HashSet<IpAddr>) -> bool {
    a.eq_ignore_ascii_case(b) || !a_ips.is_disjoint(b_ips)
}

/// The name a host connects to, after the SSH config.
fn host_name(target: &Target) -> String {
    match remote::resolve(target) {
        Ok(resolved) => resolved.hostname,
        Err(_) => match target {
            Target::Alias { alias } => alias.clone(),
            Target::Custom { host, .. } => host.clone(),
        },
    }
}

/// The devices one has: each saved host, with the provider whose servers run on it, then the
/// providers on other devices that no saved host is. Blocks.
pub fn known(hosts: &[SavedHost], providers: &[ProviderInfo]) -> Vec<Device> {
    let mut others: Vec<(&ProviderInfo, String, HashSet<IpAddr>)> = providers
        .iter()
        .filter_map(|provider| {
            let address = other_device_of(provider)?;
            let ips = ips(&address);
            Some((provider, address, ips))
        })
        .collect();
    let mut devices = Vec::new();
    for host in hosts {
        let name = host_name(&host.target);
        let name_ips = ips(&name);
        let found = others
            .iter()
            .position(|(_, address, ips)| same(&name, address, &name_ips, ips));
        let device = match found.map(|ix| others.remove(ix)) {
            Some((provider, address, _)) => Device {
                label: provider.label().to_owned(),
                host: Some(host.id.clone()),
                host_label: Some(host.label.clone()).filter(|label| label != provider.label()),
                address,
                provider: Some(provider.id.clone()),
            },
            None => Device {
                label: host.label.clone(),
                host: Some(host.id.clone()),
                host_label: None,
                address: name,
                provider: None,
            },
        };
        devices.push(device);
    }
    devices.extend(others.into_iter().map(|(provider, address, _)| Device {
        label: provider.label().to_owned(),
        host: None,
        host_label: None,
        address,
        provider: Some(provider.id.clone()),
    }));
    devices
}

/// The device of `provider`'s servers, when they run on another one. Blocks.
pub fn of_provider(hosts: &[SavedHost], provider: &ProviderInfo) -> Option<Device> {
    other_device_of(provider)?;
    known(hosts, std::slice::from_ref(provider))
        .into_iter()
        .find(|device| device.provider.as_deref() == Some(provider.id.as_str()))
}

/// Whether the device answers over SSH: `Err` says why not. Blocks (up to the connection's
/// time limit); never asks for a password.
pub fn reach(ssh: &Ssh) -> Result<(), String> {
    ssh.exec("true")
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str, hostname: &str) -> SavedHost {
        SavedHost {
            id: HostId(id.into()),
            label: id.into(),
            target: Target::Custom {
                host: hostname.into(),
                user: None,
                port: None,
                identity_file: None,
                proxy_jump: None,
            },
            pi_command: None,
            recent_folders: Vec::new(),
        }
    }

    #[test]
    fn a_host_and_the_servers_on_it_are_one_device() {
        let file = pi_config::ModelsFile::parse(
            r#"{"providers": {
                "spark": {"baseUrl": "http://192.168.1.89:8891/v1", "api": "openai-completions", "apiKey": "none", "models": [{"id": "a", "baseUrl": "http://192.168.1.89:8890/v1"}]},
                "box": {"baseUrl": "http://192.168.1.50:8000/v1", "api": "openai-completions", "apiKey": "none", "models": [{"id": "b"}]},
                "here": {"baseUrl": "http://127.0.0.1:8000/v1", "api": "openai-completions", "apiKey": "none", "models": [{"id": "c"}]}
            }}"#,
        )
        .unwrap();
        let providers = file.providers();
        let hosts = [
            host("spark-admin", "192.168.1.89"),
            host("laptop", "192.168.1.70"),
        ];
        let devices = known(&hosts, &providers);
        assert_eq!(
            devices,
            [
                Device {
                    label: "spark".into(),
                    host: Some(HostId("spark-admin".into())),
                    host_label: Some("spark-admin".into()),
                    address: "192.168.1.89".into(),
                    provider: Some("spark".into()),
                },
                Device {
                    label: "laptop".into(),
                    host: Some(HostId("laptop".into())),
                    host_label: None,
                    address: "192.168.1.70".into(),
                    provider: None,
                },
                Device {
                    label: "box".into(),
                    host: None,
                    host_label: None,
                    address: "192.168.1.50".into(),
                    provider: Some("box".into()),
                },
            ]
        );
        let spark = providers.iter().find(|p| p.id == "spark").unwrap();
        assert_eq!(
            of_provider(&hosts, spark).and_then(|device| device.host),
            Some(HostId("spark-admin".into()))
        );
        let here = providers.iter().find(|p| p.id == "here").unwrap();
        assert_eq!(of_provider(&hosts, here), None);
    }
}
