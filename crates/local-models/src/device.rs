//! Models on another device, reached over SSH: the same catalog, suggestions and folders as on
//! this computer, set up there by POSIX `sh` scripts (with `curl` and `tar`), since nothing of
//! Pistachio runs on the device.
//!
//! Only engines that come as a pinned release archive ([`runs_on_device`]) are set up this way:
//! Python engines and builds from source need more than a shell. Every download is checked
//! against its SHA-256 there, as here. The folders are those of [`crate::install`], below
//! `~/.pistachio/local-models` on the device ([`ROOT`]); `setups.json` records what was set up
//! with its port, and `run/<port>.pid` the engine that runs. An engine runs detached from the
//! SSH connection, listening on the device's network (pi reaches it at the device's address),
//! and keeps running until the device restarts or it is stopped there.
//!
//! The scripts print lines that the `parse_*` functions here read; the app runs them.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::catalog::{Build, Catalog, Engine, Format, Install, Model, MoeCache};
use crate::hardware::{self, Hardware, Os};
use crate::install::{build_folder, engine_folder};
use crate::recommend::{Choice, Suggestion, choices, suggest_among};
use crate::setups::Setup;

/// Where models go on the device, below its `$HOME`.
pub const ROOT: &str = ".pistachio/local-models";

/// Ports from here on are given to setups on a device, as on this computer.
const FIRST_PORT: u16 = 39_280;

/// Whether `engine` can be set up on a device by a script: a release archive.
pub fn runs_on_device(engine: &Engine) -> bool {
    matches!(engine.install, Install::Archive { .. })
}

/// Suggestions for a device's `hardware`, among the engines a script sets up there.
pub fn suggest(hardware: &Hardware, catalog: &'static Catalog) -> Vec<Suggestion> {
    let all = choices(hardware, catalog)
        .into_iter()
        .filter(|choice| runs_on_device(choice.engine))
        .collect();
    suggest_among(catalog, all)
}

/// `engines/<id>-<version>`, relative to [`ROOT`].
pub fn engine_path(engine: &Engine) -> String {
    format!("engines/{}", engine_folder(engine))
}

/// `models/<model>/<build>-<revision>`, relative to [`ROOT`].
pub fn model_path(model: &Model, build: &Build) -> String {
    format!("models/{}/{}", model.id, build_folder(build))
}

/// `s` as one word for `sh`.
fn quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c))
    {
        return s.to_owned();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The start of every script: into the folder, creating it.
const PREAMBLE: &str = r#"R="$HOME/.pistachio/local-models"
mkdir -p "$R" && cd "$R" || { echo "error cannot create $R"; exit 1; }
"#;

/// What is installed and runs, after [`PREAMBLE`]: `@installed` folders, `@running` ports
/// (`ready <port>` or `loading <port>`) and `@setups` (`setups.json`).
const STATUS: &str = r#"echo "@installed"
for f in engines/*/.installed models/*/*/.installed; do [ -f "$f" ] && echo "${f%/.installed}"; done
echo "@running"
for f in run/*.pid; do
  [ -f "$f" ] || continue
  p=${f#run/}; p=${p%.pid}
  if kill -0 "$(cat "$f")" 2>/dev/null; then
    if curl -fs -m 2 -o /dev/null "http://127.0.0.1:$p/health"; then echo "ready $p"; else echo "loading $p"; fi
  fi
done
echo "@setups"
cat setups.json 2>/dev/null
echo
"#;

/// Looks at the device: its system, processor, memory, graphics, free disk and tools, then
/// [`status_script`]'s report. Read with [`parse_scan`].
pub fn scan_script() -> String {
    format!(
        r#"{PREAMBLE}echo "@uname $(uname -s) $(uname -m)"
case "$(uname -s)" in
Darwin)
  echo "@cpu $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
  echo "@ram $(sysctl -n hw.memsize 2>/dev/null)"
  echo "@macos $(sw_vers -productVersion 2>/dev/null)"
  echo "@ioreg"; ioreg -rc AGXAccelerator -d1 2>/dev/null | grep gpu-core-count
  ;;
*)
  echo "@cpuinfo"; grep -m1 '^model name' /proc/cpuinfo; grep -m1 -c ' avx512f' /proc/cpuinfo
  echo "@lscpu"; lscpu 2>/dev/null | grep -m1 '^Model name'
  echo "@meminfo"; grep -m1 '^MemTotal' /proc/meminfo
  echo "@nvidia"; nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader,nounits 2>/dev/null | head -n 1
  echo "@nvsmi"
  if ! command -v nvidia-smi >/dev/null 2>&1; then echo missing
  elif ! out=$(nvidia-smi -L 2>&1); then echo failed; echo "$out" | grep -v '^[[:space:]]*$' | head -n 2
  fi
  echo "@gpus"
  if command -v lspci >/dev/null 2>&1; then
    lspci 2>/dev/null | grep -Ei 'vga|3d controller|display controller'
  else
    for d in /sys/class/drm/card*/device; do [ -f "$d/vendor" ] && echo "pci $(cat "$d/vendor")"; done | sort -u
  fi
  ;;
esac
echo "@df"; df -k "$R" 2>/dev/null
echo "@tools"; for t in cmake c++ swift; do command -v $t >/dev/null 2>&1 && echo $t; done
echo "@missing"; for t in curl tar; do command -v $t >/dev/null 2>&1 || echo $t; done
{STATUS}"#
    )
}

/// What is installed on the device and what runs. Read with [`parse_status`].
pub fn status_script() -> String {
    format!("{PREAMBLE}{STATUS}")
}

/// The lines of each `@section` (its first line's rest is the section's first line).
fn sections(text: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut map: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut current = "";
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('@') {
            let (name, value) = rest.split_once(' ').unwrap_or((rest, ""));
            current = name;
            let lines = map.entry(name).or_default();
            if !value.trim().is_empty() {
                lines.push(value.trim());
            }
        } else if !current.is_empty() {
            map.entry(current).or_default().push(line);
        }
    }
    map
}

/// What is set up on a device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// Folders with an `.installed` marker, like `engines/llama-cpp-b13030`.
    pub installed: Vec<String>,
    /// Ports whose engine runs, and whether it answers yet.
    pub running: Vec<(u16, bool)>,
    pub setups: Vec<Setup>,
}

impl State {
    pub fn engine_installed(&self, engine: &Engine) -> bool {
        self.installed.contains(&engine_path(engine))
    }

    pub fn model_installed(&self, model: &Model, build: &Build) -> bool {
        self.installed.contains(&model_path(model, build))
    }

    pub fn setup(&self, key: &str) -> Option<&Setup> {
        self.setups.iter().find(|setup| setup.key() == key)
    }

    /// Whether the engine on `port` runs: `Some(true)` once it answers.
    pub fn runs(&self, port: u16) -> Option<bool> {
        self.running
            .iter()
            .find(|(running, _)| *running == port)
            .map(|(_, ready)| *ready)
    }

    /// Bytes `choice` still needs to download there.
    pub fn missing(&self, choice: &Choice) -> u64 {
        let engine = if self.engine_installed(choice.engine) {
            0
        } else {
            crate::recommend::engine_download(choice.engine, &choice.platform)
        };
        let model = if self.model_installed(choice.model, choice.build) {
            0
        } else {
            choice.build.size
        };
        engine + model
    }

    /// A port no setup has, of those [`port_script`] may pick.
    pub fn taken_ports(&self) -> Vec<u16> {
        self.setups.iter().map(|setup| setup.port).collect()
    }
}

/// Reads what [`status_script`] printed.
pub fn parse_status(text: &str) -> State {
    let map = sections(text);
    let lines = |name: &str| map.get(name).cloned().unwrap_or_default();
    State {
        installed: lines("installed")
            .into_iter()
            .map(|line| line.trim().to_owned())
            .filter(|line| !line.is_empty())
            .collect(),
        running: lines("running")
            .into_iter()
            .filter_map(|line| {
                let (state, port) = line.trim().split_once(' ')?;
                Some((port.parse().ok()?, state == "ready"))
            })
            .collect(),
        setups: serde_json::from_str(&lines("setups").join("\n")).unwrap_or_default(),
    }
}

/// What a scan of a device found.
#[derive(Debug, Clone)]
pub struct Scan {
    pub hardware: Hardware,
    pub state: State,
    /// Tools the scripts need that the device lacks (`curl`, `tar`).
    pub missing_tools: Vec<String>,
    /// Why the graphics the device has aren't used, when it has some Pistachio doesn't use.
    pub graphics_note: Option<GraphicsNote>,
}

/// Why a device's graphics card isn't used for models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsNote {
    pub title: String,
    pub body: String,
    /// Something to fix (a driver), rather than a card Pistachio doesn't use.
    pub fixable: bool,
}

/// What the scan saw of a device's graphics cards (`lspci`'s display controllers, else the PCI
/// vendor ids in `/sys`) and of `nvidia-smi` (`missing`, or `failed` and its words), when
/// `nvidia-smi` found no card: why none is used.
fn graphics_note(gpus: &[&str], nvsmi: &[&str]) -> Option<GraphicsNote> {
    let named = |vendor: &str, ids: &str| -> Option<String> {
        let line = gpus.iter().find(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains(&vendor.to_ascii_lowercase()) || lower.contains(ids)
        })?;
        // `01:00.0 3D controller: NVIDIA Corporation GA107GLM [RTX A500 Laptop GPU] (rev a1)`.
        let model = line
            .split_once('[')
            .and_then(|(_, rest)| rest.split_once(']'))
            .map(|(model, _)| model.trim())
            .filter(|model| !model.is_empty());
        Some(match model {
            Some(model)
                if model
                    .to_ascii_lowercase()
                    .starts_with(&vendor.to_ascii_lowercase()) =>
            {
                model.to_owned()
            }
            Some(model) => format!("{vendor} {model}"),
            None => format!("An {vendor} card"),
        })
    };
    let first = |name: String| {
        let mut chars = name.chars();
        chars.next().map_or_else(String::new, |c| {
            c.to_uppercase().chain(chars).collect::<String>()
        })
    };
    if let Some(card) = named("NVIDIA", "0x10de") {
        let then = "Then scan again. Until then, models run on the processor.";
        return match nvsmi.first().map(|line| line.trim()) {
            Some("missing") => Some(GraphicsNote {
                title: "An NVIDIA card is there, but its driver isn't installed".to_owned(),
                body: format!(
                    "{}. Pistachio reads NVIDIA cards with nvidia-smi, which comes with \
                     NVIDIA's driver. Install the driver (on Ubuntu: sudo ubuntu-drivers \
                     install) and restart the device. {then}",
                    first(card)
                ),
                fixable: true,
            }),
            Some("failed") => {
                let said = nvsmi[1..].join(" ");
                let said = said.trim();
                Some(GraphicsNote {
                    title: "An NVIDIA card is there, but its driver doesn't answer".to_owned(),
                    body: format!(
                        "{}. {}This usually means the driver was updated without a restart, \
                         or doesn't match the system's kernel: restart the device, and if that \
                         doesn't help, update or reinstall NVIDIA's driver. {then}",
                        first(card),
                        if said.is_empty() {
                            String::new()
                        } else {
                            format!("nvidia-smi says: \u{201c}{said}\u{201d}. ")
                        }
                    ),
                    fixable: true,
                })
            }
            _ => None,
        };
    }
    let other = named("AMD", "0x1002")
        .or_else(|| named("Intel", "0x8086"))
        .or_else(|| named("ATI", "0x1002"))?;
    Some(GraphicsNote {
        title: format!("{} isn't used for models", first(other)),
        body: "On another device, Pistachio runs models on an NVIDIA card or an Apple chip; \
               with other graphics they run on the processor."
            .to_owned(),
        fixable: false,
    })
}

/// Reads what [`scan_script`] printed.
pub fn parse_scan(text: &str) -> Result<Scan, String> {
    let map = sections(text);
    let first = |name: &str| map.get(name).and_then(|lines| lines.first()).copied();
    let all = |name: &str| {
        map.get(name)
            .map_or_else(String::new, |lines| lines.join("\n"))
    };
    let uname = first("uname").ok_or("the device did not say what it is")?;
    let (system, machine) = uname.split_once(' ').unwrap_or((uname, ""));
    let os = match system {
        "Darwin" => Os::Macos,
        "Linux" => Os::Linux,
        other => return Err(format!("models are not set up on {other} devices")),
    };
    let mut hardware = Hardware {
        os,
        arm64: matches!(machine.trim(), "aarch64" | "arm64"),
        os_version: None,
        cpu: String::new(),
        apple: None,
        gpu_cores: None,
        ram: 0,
        gpu: None,
        avx512: false,
        free_disk: hardware::parse_df(&all("df")),
        tools: map.get("tools").map_or_else(Vec::new, |lines| {
            lines.iter().map(|line| line.trim().to_owned()).collect()
        }),
    };
    match os {
        Os::Macos => {
            first("cpu")
                .unwrap_or_default()
                .clone_into(&mut hardware.cpu);
            hardware.apple = hardware::parse_apple_chip(&hardware.cpu);
            hardware.ram = first("ram")
                .and_then(|ram| ram.trim().parse().ok())
                .unwrap_or_default();
            hardware.os_version = first("macos").and_then(hardware::parse_version);
            hardware.gpu_cores = hardware::parse_gpu_cores(&all("ioreg"));
        }
        Os::Linux | Os::Windows => {
            let cpuinfo = all("cpuinfo");
            hardware.cpu = hardware::parse_cpuinfo_name(&cpuinfo);
            if hardware.cpu.is_empty() {
                // ARM processors name no model there.
                hardware.cpu = all("lscpu")
                    .split_once(':')
                    .map_or_else(String::new, |(_, name)| name.trim().to_owned());
            }
            hardware.avx512 = cpuinfo
                .lines()
                .any(|line| line.trim().parse::<u32>().is_ok_and(|count| count > 0));
            hardware.ram = hardware::parse_meminfo(&all("meminfo")).unwrap_or_default();
            hardware.gpu = hardware::parse_nvidia_smi(&all("nvidia")).map(|mut gpu| {
                if gpu.unified {
                    gpu.vram = hardware.ram;
                }
                gpu
            });
        }
    }
    if hardware.ram == 0 {
        return Err("the device did not say how much memory it has".into());
    }
    let graphics_note = if hardware.gpu.is_none() && hardware.apple.is_none() {
        let lines = |name: &str| map.get(name).cloned().unwrap_or_default();
        graphics_note(&lines("gpus"), &lines("nvsmi"))
    } else {
        None
    };
    Ok(Scan {
        hardware,
        state: parse_status(text),
        graphics_note,
        missing_tools: map.get("missing").map_or_else(Vec::new, |lines| {
            lines
                .iter()
                .map(|line| line.trim().to_owned())
                .filter(|line| !line.is_empty())
                .collect()
        }),
    })
}

/// A file name of the catalog, safe as a path below a folder.
fn safe_name(name: &str) -> Result<&str, String> {
    let safe = !name.is_empty()
        && !name.starts_with('/')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if safe {
        Ok(name)
    } else {
        Err(format!("odd file name {name}"))
    }
}

/// The helpers the install script uses: `sha`, `size`, `unpack` and `fetch URL FILE SIZE SHA256
/// BEFORE STAGE`, which downloads (going on with what arrived), prints `progress STAGE BYTES`
/// every second, and checks the file.
const INSTALL_HELPERS: &str = r#"for t in curl tar; do command -v $t >/dev/null 2>&1 || { echo "error $t is not installed there"; exit 1; }; done
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
size() { if [ -f "$1" ]; then wc -c < "$1" | tr -d ' '; else echo 0; fi; }
unpack() { case "$1" in *.zip) unzip -q -o "$1" -d "$2" ;; *) tar -xzf "$1" -C "$2" ;; esac; }
pid=
trap '[ -n "$pid" ] && kill $pid 2>/dev/null' EXIT
trap 'exit 1' HUP INT PIPE TERM
fetch() {
  if [ "$(size "$2")" = "$3" ] && [ "$(sha "$2")" = "$4" ]; then return 0; fi
  [ "$(size "$2")" -ge "$3" ] && rm -f "$2"
  mkdir -p "$(dirname "$2")"
  curl -fsSL --retry 3 -C - -o "$2" "$1" &
  pid=$!
  while kill -0 $pid 2>/dev/null; do echo "progress $6 $(( $5 + $(size "$2") ))"; sleep 1; done
  wait $pid; s=$?; pid=
  [ $s -eq 0 ] || { echo "error downloading $(basename "$2") failed (curl exit $s)"; exit 1; }
  [ "$(sha "$2")" = "$4" ] || { rm -f "$2"; echo "error $(basename "$2") does not match its checksum"; exit 1; }
}
"#;

/// Downloads what `choice` needs on the device: its engine (a release archive, with the
/// libraries it needs next to its program) and its model, each checked, and put in place only
/// when complete. Downloads go on where a cancelled one stopped. Prints `progress <engine|model>
/// <bytes>` lines (of everything it downloads, the engine first), then `done`, or `error
/// <message>` and fails. Read with [`parse_line`].
pub fn install_script(choice: &Choice) -> Result<String, String> {
    let engine = choice.engine;
    let Install::Archive { binary, assets, .. } = &engine.install else {
        return Err(format!("{} is not set up on other devices", engine.name));
    };
    let asset = assets
        .get(&choice.platform)
        .ok_or_else(|| format!("{} has no download for that device", engine.name))?;
    if choice.build.format == Format::Gturbo {
        return Err("this model is not set up on other devices".into());
    }
    let binary_name = binary.rsplit('/').next().unwrap_or(binary);
    let mut script = format!("{PREAMBLE}{INSTALL_HELPERS}base=0\n");
    let e = quote(&engine_path(engine));
    let _ = writeln!(
        script,
        r#"E={e}
if [ ! -f "$E/.installed" ]; then
  rm -rf "$E.partial"; mkdir -p "$E.partial/files" downloads || exit 1
  fetch {url} downloads/{name} {size} {sha} 0 engine
  unpack downloads/{name} "$E.partial/files" || {{ echo "error {name} could not be unpacked"; exit 1; }}
  bin=$(find "$E.partial/files" -name {bin} ! -type d | awk -F/ '{{print NF, $0}}' | sort -n | head -n 1 | cut -d' ' -f2-)
  [ -n "$bin" ] || {{ echo "error {bin} is not in {name}"; exit 1; }}
  chmod +x "$bin"; dir=$(dirname "$bin")"#,
        url = quote(&asset.url),
        name = quote(&safe_name(&asset.name)?.replace('/', "_")),
        size = asset.size,
        sha = quote(&asset.sha256),
        bin = quote(binary_name),
    );
    let mut before = asset.size;
    for (ix, extra) in asset.extras.iter().enumerate() {
        let _ = writeln!(
            script,
            r#"  fetch {url} downloads/{name} {size} {sha} {before} engine
  rm -rf "$E.partial/extra"; mkdir -p "$E.partial/extra"
  unpack downloads/{name} "$E.partial/extra" || {{ echo "error {name} could not be unpacked"; exit 1; }}
  find "$E.partial/extra" ! -type d -exec mv -f {{}} "$dir/" \;
  rm -rf "$E.partial/extra" # extra {ix}"#,
            url = quote(&extra.url),
            name = quote(&safe_name(&extra.name)?.replace('/', "_")),
            size = extra.size,
            sha = quote(&extra.sha256),
        );
        before += extra.size;
    }
    let _ = writeln!(
        script,
        r#"  printf '{{"version":"%s","binary":"%s"}}' {version} "${{bin#$E.partial/}}" > "$E.partial/.installed"
  rm -rf "$E" && mv "$E.partial" "$E" || exit 1
  rm -f downloads/{name}{extras}
  base={before}
fi"#,
        version = quote(engine.version()),
        name = quote(&asset.name.replace('/', "_")),
        extras = asset.extras.iter().fold(String::new(), |mut all, extra| {
            let _ = write!(all, " downloads/{}", quote(&extra.name.replace('/', "_")));
            all
        }),
    );
    let m = quote(&model_path(choice.model, choice.build));
    let _ = writeln!(
        script,
        r#"M={m}
if [ ! -f "$M/.installed" ]; then
  mkdir -p "$M.partial" || exit 1"#
    );
    let mut done = 0;
    for file in &choice.build.files {
        let _ = writeln!(
            script,
            r#"  fetch {url} "$M.partial"/{name} {size} {sha} $((base + {done})) model"#,
            url = quote(&file.url),
            name = quote(safe_name(&file.name)?),
            size = file.size,
            sha = quote(&file.sha256),
        );
        done += file.size;
    }
    let _ = writeln!(
        script,
        r#"  printf '%s' {revision} > "$M.partial/.installed"
  rm -rf "$M" && mv "$M.partial" "$M" || exit 1
fi
echo done"#,
        revision = quote(choice.build.revision.as_deref().unwrap_or_default()),
    );
    Ok(script)
}

/// Picks a port on the device that no setup has (`taken`) and nothing listens on, on any of
/// its addresses (`ss`, else `lsof`, besides a connection to it). Prints `port <port>`. Read
/// with [`parse_line`].
pub fn port_script(taken: &[u16]) -> String {
    let taken = taken.iter().fold(String::new(), |mut all, port| {
        let _ = write!(all, " {port}");
        all
    });
    format!(
        r#"{PREAMBLE}listened() {{
  if command -v ss >/dev/null 2>&1; then
    ss -tln 2>/dev/null | awk '{{print $4}}' | grep -q "[:.]$1\$"
  elif command -v lsof >/dev/null 2>&1; then
    lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1
  else
    return 1
  fi
}}
for p in $(seq {FIRST_PORT} {last}); do
  case "{taken} " in *" $p "*) continue ;; esac
  listened "$p" && continue
  curl -s -m 1 -o /dev/null "http://127.0.0.1:$p/"
  [ $? -eq 7 ] && {{ echo "port $p"; exit 0; }}
done
echo "error no free port"; exit 1
"#,
        last = FIRST_PORT + 199,
    )
}

/// Writes `setups` as the device's `setups.json`.
pub fn save_setups_script(setups: &[Setup]) -> Result<String, String> {
    Ok(format!("{PREAMBLE}{}", write_setups(setups)?))
}

/// The lines that write `setups` as `setups.json`, after [`PREAMBLE`].
fn write_setups(setups: &[Setup]) -> Result<String, String> {
    let text = serde_json::to_string_pretty(setups).map_err(|error| error.to_string())?;
    Ok(format!(
        "cat > setups.json.tmp <<'PISTACHIO_SETUPS'\n{text}\nPISTACHIO_SETUPS\nmv setups.json.tmp setups.json\n"
    ))
}

/// Stops `setup`'s engine on the device, forgets it (`others` are the setups that stay) and
/// deletes its model and its engine, each unless one of `others` uses it too. Prints `done`.
pub fn remove_script(catalog: &Catalog, setup: &Setup, others: &[Setup]) -> Result<String, String> {
    let mut delete = String::new();
    let shares_model = others
        .iter()
        .any(|other| other.model == setup.model && other.build == setup.build);
    if !shares_model
        && let Some(model) = catalog.model(&setup.model)
        && let Some(build) = model.build(&setup.build)
    {
        let _ = writeln!(
            delete,
            "rm -rf {}; rmdir {} 2>/dev/null",
            quote(&model_path(model, build)),
            quote(&format!("models/{}", safe_name(&model.id)?))
        );
    }
    let shares_engine = others.iter().any(|other| other.engine == setup.engine);
    if !shares_engine && let Some(engine) = catalog.engine(&setup.engine) {
        // All its versions: an older one may be left from before an update.
        let _ = writeln!(delete, "rm -rf engines/{}-*", safe_name(&engine.id)?);
    }
    Ok(format!(
        r#"{PREAMBLE}P={port}; F="run/$P.pid"
if [ -f "$F" ]; then
  pid=$(cat "$F"); kill "$pid" 2>/dev/null; n=0
  while kill -0 "$pid" 2>/dev/null && [ $n -lt 10 ]; do sleep 1; n=$((n + 1)); done
  kill -9 "$pid" 2>/dev/null; rm -f "$F"
fi
rm -f "logs/$P.log"
{setups}{delete}echo done
"#,
        port = setup.port,
        setups = write_setups(others)?,
    ))
}

/// The command line `setup` runs with, as `sh` words: the engine's launch with the device's
/// paths, listening on the device's network rather than only on itself.
fn launch(catalog: &Catalog, setup: &Setup, cache: Option<MoeCache>) -> Result<String, String> {
    let engine = catalog
        .engine(&setup.engine)
        .ok_or("its engine is no longer in the catalog")?;
    let model = catalog
        .model(&setup.model)
        .ok_or("its model is no longer in the catalog")?;
    let build = model
        .build(&setup.build)
        .ok_or("its build is no longer in the catalog")?;
    let dir = model_path(model, build);
    let file = build
        .model_file()
        .map(|file| format!("{dir}/{}", file.name));
    let path = |relative: &str| format!("\"$R\"/{}", quote(relative));
    let fill = |arg: &str| -> String {
        // Placeholders become shell expansions, the rest is quoted.
        let mut word = String::new();
        let mut rest = arg;
        while let Some(start) = rest.find('{') {
            let Some(len) = rest[start..].find('}') else {
                break;
            };
            let (before, name) = (&rest[..start], &rest[start + 1..start + len]);
            if !before.is_empty() {
                word.push_str(&quote(before));
            }
            let value = match name {
                "bin" => "\"$BIN\"".to_owned(),
                "model" => path(file.as_deref().unwrap_or(&dir)),
                "model_dir" => path(&dir),
                "upstream" => quote(&build.repo),
                "id" => quote(&model.id),
                "port" => setup.port.to_string(),
                "ctx" => setup.context.to_string(),
                "moe_cache_mib" | "fit_target_mib" if cache.is_some() => {
                    cache.map_or_else(String::new, |cache| cache.fill(&format!("{{{name}}}")))
                }
                other => quote(&format!("{{{other}}}")),
            };
            word.push_str(&value);
            rest = &rest[start + len + 1..];
        }
        if !rest.is_empty() || word.is_empty() {
            word.push_str(&quote(rest));
        }
        word
    };
    let mut words = Vec::new();
    let mut host_next = false;
    for arg in model.launch(engine, build, cache) {
        if host_next && arg == "127.0.0.1" {
            words.push("0.0.0.0".to_owned());
        } else {
            words.push(fill(arg));
        }
        host_next = arg == "--host";
    }
    Ok(words.join(" "))
}

/// Starts `setup`'s engine on the device, detached from the connection, unless it runs, and
/// waits until it answers: prints `loading` every second, then `ready`. When the engine stops
/// instead, prints the end of its log (`log <line>` each) and `exited`, and fails ([`why_stopped`]
/// reads why). Read with [`parse_line`].
pub fn run_script(catalog: &Catalog, setup: &Setup) -> Result<String, String> {
    let engine = catalog
        .engine(&setup.engine)
        .ok_or("its engine is no longer in the catalog")?;
    let model = catalog
        .model(&setup.model)
        .ok_or("its model is no longer in the catalog")?;
    let build = model
        .build(&setup.build)
        .ok_or("its build is no longer in the catalog")?;
    let command = launch(catalog, setup, None)?;
    // With a cache of experts on the card, and if the engine stops before it answers, without.
    let cache = setup
        .moe_cache()
        .filter(|_| !engine.moe_cache_args.is_empty());
    let (first, plain) = match cache {
        Some(cache) => (launch(catalog, setup, Some(cache))?, command),
        None => (command, String::new()),
    };
    // Starts `command` detached, logging to `$L`, and saves its process id in `$F`.
    let start = |command: &str, indent: &str| {
        let mut text = String::new();
        for line in [
            "if command -v setsid >/dev/null 2>&1; then".to_owned(),
            format!("  setsid {command} >\"$L\" 2>&1 </dev/null &"),
            "else".to_owned(),
            format!("  nohup {command} >\"$L\" 2>&1 </dev/null &"),
            "fi".to_owned(),
            "echo $! > \"$F\"".to_owned(),
        ] {
            text.push_str(indent);
            text.push_str(&line);
            text.push('\n');
        }
        text
    };
    let retry = if plain.is_empty() {
        String::new()
    } else {
        format!(
            "    if [ -z \"$again\" ]; then\n      again=1; cd \"$R/$E\" || exit 1\n{}      cd \"$R\"; pid=$(cat \"$F\"); continue\n    fi\n",
            start(&plain, "      ")
        )
    };
    Ok(format!(
        r#"{PREAMBLE}E={e}; M={m}; P={port}
# Until the catalog's version is downloaded, the last one installed runs.
if [ ! -f "$E/.installed" ]; then
  old=$(ls -t engines/{id}-*/.installed 2>/dev/null | grep -v '\.partial/' | head -n 1)
  [ -n "$old" ] && E=${{old%/.installed}}
fi
[ -f "$E/.installed" ] || {{ echo "error its engine is not installed"; exit 1; }}
[ -f "$M/.installed" ] || {{ echo "error its model is not downloaded"; exit 1; }}
BIN="$R/$E/$(sed -n 's/.*"binary":"\([^"]*\)".*/\1/p' "$E/.installed")"
mkdir -p run logs
F="$R/run/$P.pid"; L="$R/logs/$P.log"
if ! {{ [ -f "$F" ] && kill -0 "$(cat "$F")" 2>/dev/null; }}; then
  cd "$R/$E" || exit 1
  export HF_HUB_OFFLINE=1
{first}  cd "$R"
fi
pid=$(cat "$F"); n=0; again=
while :; do
  if curl -fs -m 2 -o /dev/null "http://127.0.0.1:$P{health}"; then echo ready; exit 0; fi
  if ! kill -0 "$pid" 2>/dev/null; then
{retry}    grep -v '^[[:space:]]*$' "$L" | tail -n {LOG_LINES} | sed 's/^/log /'
    echo exited; rm -f "$F"; exit 1
  fi
  n=$((n + 1)); [ $n -gt 600 ] && {{ echo "error it does not answer"; exit 1; }}
  echo loading; sleep 1
done
"#,
        e = quote(&engine_path(engine)),
        id = safe_name(&engine.id)?,
        m = quote(&model_path(model, build)),
        port = setup.port,
        health = quote(&engine.health),
        first = start(&first, "  "),
    ))
}

/// A line a script printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Bytes downloaded so far, of the engine or the model.
    Progress {
        model: bool,
        bytes: u64,
    },
    Port(u16),
    Loading,
    Ready,
    Done,
    Error(String),
    /// A line of the engine's log, after it stopped.
    Log(String),
    /// The engine stopped before it answered (its log came before).
    Exited,
}

/// How many of the log's last lines come back when the engine stops.
const LOG_LINES: usize = 40;

/// Why an engine stopped before it answered, from the end of its log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// Its port is in use by another program: another one works.
    PortTaken,
    /// It ran out of memory.
    OutOfMemory,
    /// The engine's own words: its error lines, plainer.
    Said(String),
}

/// Reads why the engine stopped from the end of its `log`.
pub fn why_stopped(log: &[String]) -> Stopped {
    let has = |needles: &[&str]| {
        log.iter().any(|line| {
            let line = line.to_ascii_lowercase();
            needles.iter().any(|needle| line.contains(needle))
        })
    };
    if has(&[
        "couldn't bind",
        "could not bind",
        "address already in use",
        "error while attempting to bind",
        "errno 98",
    ]) {
        return Stopped::PortTaken;
    }
    if has(&[
        "out of memory",
        "failed to allocate",
        "unable to allocate",
        "cannot allocate memory",
        "std::bad_alloc",
    ]) {
        return Stopped::OutOfMemory;
    }
    let errors: Vec<&str> = log
        .iter()
        .map(|line| plain_log_line(line))
        .filter(|line| is_error_line(line))
        .collect();
    let said = match errors.as_slice() {
        [] => log.last().map_or("", |line| plain_log_line(line)),
        // The cause comes first, then what the engine did about it.
        [.., cause, last] => return Stopped::Said(format!("{cause}; {last}")),
        [only] => only,
    };
    Stopped::Said(if said.is_empty() {
        "it stopped without saying why".to_owned()
    } else {
        said.to_owned()
    })
}

/// A log line without llama.cpp's prefix (`0.00.020.422 E srv  server_run: `).
fn plain_log_line(line: &str) -> &str {
    let line = line.trim();
    let mut words = line.splitn(4, char::is_whitespace);
    let (Some(time), Some(level)) = (words.next(), words.next()) else {
        return line;
    };
    let stamped = !time.is_empty() && time.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !stamped || !matches!(level, "I" | "W" | "E" | "D") {
        return line;
    }
    let rest = line[time.len()..].trim_start()[level.len()..].trim_start();
    // The function (`server_run:`), after the part (`srv`) when there is one.
    let mut words = rest.split_whitespace();
    let function = match (words.next(), words.next()) {
        (Some(first), _) if first.ends_with(':') => first,
        (Some(_), Some(second)) if second.ends_with(':') => second,
        _ => return rest,
    };
    rest.split_once(function)
        .map_or(rest, |(_, after)| after.trim_start())
}

fn is_error_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "error",
        "failed",
        "couldn't",
        "could not",
        "cannot",
        "unable",
        "exception",
        "abort",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

pub fn parse_line(line: &str) -> Option<Line> {
    let line = line.trim();
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    Some(match word {
        "progress" => {
            let (stage, bytes) = rest.split_once(' ')?;
            Line::Progress {
                model: stage == "model",
                bytes: bytes.trim().parse().ok()?,
            }
        }
        "port" => Line::Port(rest.trim().parse().ok()?),
        "loading" => Line::Loading,
        "ready" => Line::Ready,
        "done" => Line::Done,
        "exited" => Line::Exited,
        "log" => Line::Log(rest.to_owned()),
        "error" => Line::Error(if rest.trim().is_empty() {
            "it stopped".to_owned()
        } else {
            rest.trim().to_owned()
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::catalog;
    use crate::hardware::Vendor;

    const SPARK: &str = "@uname Linux aarch64
@cpuinfo
0
@lscpu
Model name:                              Cortex-X925
@meminfo
MemTotal:       127535316 kB
@nvidia
NVIDIA GB10, [N/A], 580.159.03
@df
Filesystem     1K-blocks      Used Available Use% Mounted on
/dev/nvme0n1p3 969449876 871294048  48836816  95% /
@tools
cmake
c++
@missing
@installed
engines/llama-cpp-b13030
@running
ready 39280
loading 39281
@setups
[{\"model\": \"m\", \"build\": \"b\", \"engine\": \"llama-cpp\", \"port\": 39280, \"context\": 32768}]
";

    #[test]
    fn reads_a_device() {
        let scan = parse_scan(SPARK).unwrap();
        let hardware = &scan.hardware;
        assert_eq!(hardware.os, Os::Linux);
        assert!(hardware.arm64);
        assert_eq!(hardware.cpu, "Cortex-X925");
        assert!(!hardware.avx512);
        assert_eq!(hardware.ram, 127_535_316 * 1024);
        let gpu = hardware.gpu.as_ref().unwrap();
        assert_eq!(gpu.vendor, Vendor::Nvidia);
        assert!(gpu.unified);
        assert_eq!(gpu.vram, hardware.ram);
        assert_eq!(hardware.free_disk, Some(48_836_816 * 1024));
        assert_eq!(hardware.tools, ["cmake", "c++"]);
        assert_eq!(scan.missing_tools, Vec::<String>::new());
        assert_eq!(scan.state.installed, ["engines/llama-cpp-b13030"]);
        assert_eq!(scan.state.running, [(39280, true), (39281, false)]);
        assert_eq!(scan.state.setups.len(), 1);
        assert_eq!(scan.state.runs(39280), Some(true));
        assert_eq!(scan.state.runs(39282), None);
        // The spark runs CUDA builds of llama.cpp.
        let suggestions = suggest(hardware, catalog());
        assert!(!suggestions.is_empty());
        for suggestion in &suggestions {
            for choice in suggestion.default.iter().chain(&suggestion.specialized) {
                assert!(runs_on_device(choice.engine));
            }
        }
        assert!(
            suggestions
                .iter()
                .filter_map(|s| s.default.as_ref())
                .any(|c| c.platform == "linux-arm64-cuda")
        );
    }

    #[test]
    fn a_device_that_says_nothing_is_not_guessed() {
        assert!(parse_scan("").is_err());
        assert!(parse_scan("@uname Linux x86_64\n").is_err());
        assert!(parse_scan("@uname FreeBSD amd64\n").is_err());
    }

    #[test]
    fn tells_why_an_engine_stopped() {
        let log = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        let bound = log(&[
            "0.00.019.880 I srv  server_run: listening",
            "0.00.020.400 E srv  start: couldn't bind HTTP server socket, hostname: 0.0.0.0, port: 39280",
            "0.00.020.422 E srv  server_run_i: exiting due to HTTP server error",
        ]);
        assert_eq!(why_stopped(&bound), Stopped::PortTaken);
        let oom = log(&["ggml_backend_cpu_buffer_type_alloc_buffer: failed to allocate buffer"]);
        assert_eq!(why_stopped(&oom), Stopped::OutOfMemory);
        let said = log(&[
            "0.00.010.000 I main: loading",
            "0.00.020.000 E llama_model_load: error loading model: tensor 'x' has wrong shape",
            "0.00.020.100 E main: exiting due to model loading error",
        ]);
        assert_eq!(
            why_stopped(&said),
            Stopped::Said(
                "error loading model: tensor 'x' has wrong shape; exiting due to model loading error"
                    .into()
            )
        );
        assert_eq!(
            why_stopped(&log(&["Segmentation fault"])),
            Stopped::Said("Segmentation fault".into())
        );
        assert_eq!(
            why_stopped(&[]),
            Stopped::Said("it stopped without saying why".into())
        );
    }

    #[test]
    fn says_why_graphics_are_not_used() {
        let nvidia =
            "01:00.0 3D controller: NVIDIA Corporation GA107GLM [RTX A500 Laptop GPU] (rev a1)";
        let intel = "00:02.0 VGA compatible controller: Intel Corporation Raptor Lake-P [Iris Xe Graphics] (rev 04)";
        let missing = graphics_note(&[intel, nvidia], &["missing"]).unwrap();
        assert!(missing.title.contains("driver isn't installed"));
        assert!(missing.body.starts_with("NVIDIA RTX A500 Laptop GPU."));
        let failed = graphics_note(
            &[nvidia],
            &[
                "failed",
                "NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.",
            ],
        )
        .unwrap();
        assert!(failed.title.contains("doesn't answer"));
        assert!(
            failed
                .body
                .contains("couldn't communicate with the NVIDIA driver")
        );
        assert!(failed.fixable);
        let intel_only = graphics_note(&[intel], &["missing"]).unwrap();
        assert_eq!(
            intel_only.title,
            "Intel Iris Xe Graphics isn't used for models"
        );
        assert!(!intel_only.fixable);
        let sysfs = graphics_note(&["pci 0x10de"], &["missing"]).unwrap();
        assert!(sysfs.body.starts_with("An NVIDIA card."));
        assert_eq!(graphics_note(&[], &["missing"]), None);
        // nvidia-smi answers: the card is read, nothing to say.
        assert_eq!(graphics_note(&[nvidia], &[]), None);
    }

    #[test]
    fn reads_the_graphics_in_a_scan() {
        let scan = parse_scan(
            "@uname Linux x86_64\n@cpuinfo\nmodel name\t: Intel i7\n0\n@meminfo\n\
             MemTotal: 32000000 kB\n@nvidia\n@nvsmi\nmissing\n@gpus\n\
             01:00.0 3D controller: NVIDIA Corporation GA107GLM [RTX A500 Laptop GPU]\n",
        )
        .unwrap();
        assert!(scan.hardware.gpu.is_none());
        assert!(
            scan.graphics_note
                .unwrap()
                .title
                .contains("isn't installed")
        );
    }

    #[test]
    fn the_port_is_checked_on_every_address() {
        let script = port_script(&[]);
        assert!(script.contains("ss -tln"));
        assert!(script.contains("lsof -nP"));
    }

    #[test]
    fn reads_script_lines() {
        assert_eq!(
            parse_line("progress model 1234"),
            Some(Line::Progress {
                model: true,
                bytes: 1234
            })
        );
        assert_eq!(parse_line("port 39281"), Some(Line::Port(39281)));
        assert_eq!(parse_line("ready"), Some(Line::Ready));
        assert_eq!(
            parse_line("error curl is not installed there"),
            Some(Line::Error("curl is not installed there".into()))
        );
        assert_eq!(parse_line("error "), Some(Line::Error("it stopped".into())));
        assert_eq!(
            parse_line("log   E srv x"),
            Some(Line::Log("  E srv x".into()))
        );
        assert_eq!(parse_line("exited"), Some(Line::Exited));
        assert_eq!(parse_line("something else"), None);
    }

    #[test]
    fn launches_on_the_device_network_with_its_paths() {
        let setup = Setup {
            model: "minicpm5-2b".into(),
            build: "gguf-q4_k_m".into(),
            engine: "llama-cpp".into(),
            port: 39280,
            context: 32768,
            moe_cache_mib: None,
        };
        let command = launch(catalog(), &setup, None).unwrap();
        assert!(command.starts_with("\"$BIN\" --model \"$R\"/models/minicpm5-2b/"));
        assert!(command.contains("--host 0.0.0.0 --port 39280"));
        assert!(command.contains("--ctx-size 32768"));
        assert!(!command.contains('{'));
        let script = run_script(catalog(), &setup).unwrap();
        assert!(script.contains("setsid \"$BIN\""));
    }

    /// A build's own arguments (Qwen4's separate n-gram table), the MTP layer's, and on an
    /// NVIDIA card too small for the model a cache of experts, which a second start leaves out
    /// when the engine stops before it answers.
    #[test]
    fn launches_with_the_build_table_and_a_cache_of_experts() {
        let setup = Setup {
            model: "qwen4-35b-a3b".into(),
            build: "gguf-gsq-iq2_s".into(),
            engine: "llama-cpp".into(),
            port: 39281,
            context: 32768,
            moe_cache_mib: None,
        };
        let plain = launch(catalog(), &setup, None).unwrap();
        assert!(plain.contains("--model \"$R\"/models/qwen4-35b-a3b/gguf-gsq-iq2_s-"));
        assert!(plain.contains("/Qwen4-35B-A3B-GSQ-RCO-IQ2_S-00001-of-00002.gguf"));
        assert!(plain.contains("--ple \"$R\"/models/qwen4-35b-a3b/gguf-gsq-iq2_s-"));
        assert!(plain.contains("/ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf"));
        assert!(plain.contains("--spec-type draft-mtp"));
        assert!(!plain.contains("moe-cache") && !plain.contains('{'));
        let script = run_script(catalog(), &setup).unwrap();
        assert!(!script.contains("again=1"));

        let cached = Setup {
            moe_cache_mib: Some(2575),
            ..setup
        };
        let command = launch(catalog(), &cached, cached.moe_cache()).unwrap();
        assert!(command.contains("--cpu-moe --moe-cache-mib 2575 --fit-target 3599"));
        let script = run_script(catalog(), &cached).unwrap();
        let first = script.find("--moe-cache-mib 2575").unwrap();
        let again = script.find("again=1").unwrap();
        assert!(first < again);
        assert!(!script[again..].contains("moe-cache"), "{script}");
        assert!(script[again..].contains("setsid \"$BIN\""));
        let check = std::process::Command::new("sh")
            .args(["-n", "-c", &script])
            .status()
            .unwrap();
        assert!(check.success(), "{script}");
    }

    #[test]
    fn installs_pinned_archives_only() {
        let catalog = catalog();
        let hardware = parse_scan(SPARK).unwrap().hardware;
        let choice = choices(&hardware, catalog)
            .into_iter()
            .find(|choice| runs_on_device(choice.engine) && choice.build.files.len() == 1)
            .unwrap();
        let script = install_script(&choice).unwrap();
        let Install::Archive { assets, .. } = &choice.engine.install else {
            unreachable!()
        };
        let asset = &assets[&choice.platform];
        assert!(script.contains(&asset.sha256));
        assert!(script.contains(&choice.build.files[0].sha256));
        assert!(script.contains(&format!("base={}", asset.download())));
        assert!(script.trim_end().ends_with("echo done"));
        assert_eq!(safe_name("../x"), Err("odd file name ../x".into()));
        assert_eq!(safe_name("a/b.gguf"), Ok("a/b.gguf"));
    }

    #[test]
    fn removes_what_no_other_setup_uses() {
        let catalog = catalog();
        let hardware = parse_scan(SPARK).unwrap().hardware;
        let choice = choices(&hardware, catalog)
            .into_iter()
            .find(|choice| runs_on_device(choice.engine))
            .unwrap();
        let setup = Setup {
            model: choice.model.id.clone(),
            build: choice.build.id.clone(),
            engine: choice.engine.id.clone(),
            port: 39280,
            context: choice.context,
            moe_cache_mib: None,
        };
        let model = model_path(choice.model, choice.build);
        let alone = remove_script(catalog, &setup, &[]).unwrap();
        assert!(alone.contains("P=39280; F=\"run/$P.pid\""));
        assert!(alone.contains(&format!("rm -rf {model};")));
        assert!(alone.contains(&format!("rm -rf engines/{}-*\n", choice.engine.id)));
        assert!(alone.contains("[]\nPISTACHIO_SETUPS"));
        // Another model on the same engine keeps the engine.
        let other = Setup {
            model: "other".into(),
            build: "b".into(),
            port: 39281,
            ..setup.clone()
        };
        let shared = remove_script(catalog, &setup, std::slice::from_ref(&other)).unwrap();
        assert!(shared.contains(&format!("rm -rf {model};")));
        assert!(!shared.contains("rm -rf engines/"));
        assert!(shared.contains("\"port\": 39281"));
        assert!(shared.trim_end().ends_with("echo done"));
    }

    /// After an update of Pistachio with a newer engine, a device's older one still runs, and is
    /// deleted with the rest.
    #[cfg(unix)]
    #[test]
    fn an_older_engine_runs_until_the_new_one_is_there() {
        let catalog = catalog();
        let model = catalog.model("qwen4-35b-a3b").unwrap();
        let build = model.build("gguf-gsq-iq2_s").unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let setup = Setup {
            model: model.id.clone(),
            build: build.id.clone(),
            engine: "llama-cpp".into(),
            port: port.local_addr().unwrap().port(),
            context: 4096,
            moe_cache_mib: None,
        };
        drop(port);
        let home = tempfile::tempdir().unwrap();
        let run = |script: &str| {
            let out = std::process::Command::new("/bin/sh")
                .args(["-c", script])
                .env("HOME", home.path())
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let script = run_script(catalog, &setup).unwrap();
        assert!(run(&script).contains("error its engine is not installed"));

        let root = home.path().join(ROOT);
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(&format!("{}/.installed", model_path(model, build)), "x");
        let old = "engines/llama-cpp-b1";
        write(
            &format!("{old}/.installed"),
            r#"{"version":"b1","binary":"engine.sh"}"#,
        );
        write(&format!("{old}/health"), "ok");
        write(
            &format!("{old}/engine.sh"),
            "#!/bin/sh\nwhile [ \"$1\" != --port ]; do shift; done\nexec python3 -m http.server \"$2\" --bind 127.0.0.1\n",
        );
        crate::install::make_executable(&root.join(old).join("engine.sh")).unwrap();
        let out = run(&script);
        let removed = run(&remove_script(catalog, &setup, &[]).unwrap());
        assert!(out.trim_end().ends_with("ready"), "{out}");
        assert!(removed.trim_end().ends_with("done"), "{removed}");
        assert!(!root.join(old).exists());
    }

    #[test]
    fn quotes_for_sh() {
        assert_eq!(quote("plain-1.2/x"), "plain-1.2/x");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote(""), "''");
        let setups = vec![Setup {
            model: "m".into(),
            build: "b".into(),
            engine: "e".into(),
            port: 1,
            context: 2,
            moe_cache_mib: None,
        }];
        let script = save_setups_script(&setups).unwrap();
        let state = parse_status(&format!(
            "@setups\n{}\n",
            serde_json::to_string_pretty(&setups).unwrap()
        ));
        assert_eq!(state.setups, setups);
        assert!(script.contains("<<'PISTACHIO_SETUPS'"));
        assert!(port_script(&[39280]).contains("case \" 39280 \" in"));
    }
}
