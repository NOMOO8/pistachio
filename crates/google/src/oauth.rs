//! Signing in with Google the way Google asks desktop apps to: the browser opens Google's
//! sign-in page, and Google sends the browser back to a port Pistachio listens on for the
//! moment, with a code Pistachio trades for tokens (with PKCE, so a code caught on the way is
//! useless to anyone else).

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use anyhow::{Context as _, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::{Client, SignedOut, http};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
/// Who signed in, from Drive itself (so that Drive is the only thing asked for).
pub const ABOUT_URL: &str =
    "https://www.googleapis.com/drive/v3/about?fields=user(displayName,emailAddress)";

/// Drive: every file the user can open, which is what reading other members' files takes.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";

/// What Pistachio asks for: Drive alone. Asked for together with name and email, Google's
/// consent page gives Drive a checkbox of its own, which people leave unticked; alone it is
/// one Allow. Drive tells who signed in ([`user_info`]).
pub const SCOPES: &[&str] = &[DRIVE_SCOPE];

/// Sending email as the user: Pistachio's own invitation, from their address. Asked for on its
/// own, at the first invitation, so that signing in stays one Allow.
pub const GMAIL_SEND_SCOPE: &str = "https://www.googleapis.com/auth/gmail.send";

/// `bytes` random bytes, URL-safe base64.
pub fn random_string(bytes: usize) -> String {
    let mut buf = vec![0; bytes];
    getrandom::fill(&mut buf).expect("the system's random source");
    URL_SAFE_NO_PAD.encode(buf)
}

/// A PKCE pair: the challenge goes to the sign-in page, the verifier with the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Self {
        Self::from_verifier(random_string(32))
    }

    pub fn from_verifier(verifier: String) -> Self {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }
}

/// The user closed the sign-in page's request ("Cancel" at Google, or Pistachio's own cancel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("sign-in was cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// What Google's redirect gave: the code to trade for tokens, with what the trade needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub code: String,
    pub verifier: String,
    pub redirect_uri: String,
}

/// A sign-in under way: the page to open in the browser, and the port its answer comes to.
#[derive(Debug)]
pub struct SignIn {
    listener: TcpListener,
    client_id: String,
    redirect_uri: String,
    state: String,
    pkce: Pkce,
    url: String,
    /// Whether this asks for Drive (signing in), not for sending email.
    drive: bool,
}

impl SignIn {
    /// Starts listening for Google's answer. `login_hint` picks an account in advance (for
    /// signing in again as the same one).
    pub fn start(client: &Client, login_hint: Option<&str>) -> anyhow::Result<Self> {
        Self::start_for(client, login_hint, SCOPES)
    }

    /// Asks the signed-in account (`email`) to let Pistachio send email as it, on top of what
    /// it already allows.
    pub fn start_gmail(client: &Client, email: &str) -> anyhow::Result<Self> {
        Self::start_for(client, Some(email), &[GMAIL_SEND_SCOPE])
    }

    fn start_for(
        client: &Client,
        login_hint: Option<&str>,
        scopes: &[&str],
    ) -> anyhow::Result<Self> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).context("listening for Google's answer")?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}");
        let state = random_string(16);
        let pkce = Pkce::generate();
        let drive = scopes.contains(&DRIVE_SCOPE);
        let url = auth_url_with(
            &AuthRequest {
                redirect_uri: &redirect_uri,
                state: &state,
                pkce: &pkce,
                login_hint,
                scopes,
                // Adding to the account just signed in to: no account chooser.
                again: !drive,
            },
            &client.id,
        );
        Ok(Self {
            listener,
            client_id: client.id.clone(),
            redirect_uri,
            state,
            pkce,
            url,
            drive,
        })
    }

    /// The page to open in the browser.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits (blocking) until the browser comes back from Google, `timeout` passes, or
    /// `cancelled` says so, and shows the browser a page saying how it went.
    pub fn wait(self, timeout: Duration, cancelled: impl Fn() -> bool) -> anyhow::Result<Grant> {
        self.listener.set_nonblocking(true)?;
        let deadline = Instant::now() + timeout;
        loop {
            if cancelled() {
                return Err(Cancelled.into());
            }
            if Instant::now() >= deadline {
                bail!(
                    "Google didn't answer within {} minutes",
                    timeout.as_secs() / 60
                );
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(result) = self.answer(stream) {
                        return result.map(|code| Grant {
                            code,
                            verifier: self.pkce.verifier.clone(),
                            redirect_uri: self.redirect_uri.clone(),
                        });
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Answers one request to the port: `None` when it isn't Google's redirect (the browser
    /// asking for a favicon), else the code or why there is none.
    fn answer(&self, mut stream: TcpStream) -> Option<anyhow::Result<String>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let target = read_request_target(&stream)?;
        let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
        if url.path() != "/" {
            respond(&mut stream, "404 Not Found", "");
            return None;
        }
        // Not this sign-in's answer (another page on this computer can send the browser here):
        // ignored, so that it can't end the sign-in.
        if !url
            .query_pairs()
            .any(|(key, value)| key == "state" && value == self.state)
        {
            let page = page(
                "Not Pistachio's sign-in",
                "This page isn't from Google's sign-in.",
            );
            respond(&mut stream, "400 Bad Request", &page);
            return None;
        }
        let result = redirect_result(&url, &self.state);
        // Drive left out (an older consent page's checkbox): ask again rather than finish a
        // sign-in that can't share anything.
        if self.drive && result.is_ok() && !drive_granted(&url) {
            let again = auth_url_with(
                &AuthRequest {
                    redirect_uri: &self.redirect_uri,
                    state: &self.state,
                    pkce: &self.pkce,
                    login_hint: None,
                    scopes: SCOPES,
                    again: true,
                },
                &self.client_id,
            );
            respond(&mut stream, "200 OK", &ask_again_page(&again));
            return None;
        }
        let page = match &result {
            Ok(_) if !self.drive => page(
                "Pistachio can send your invitations",
                "You can close this tab and go back to Pistachio.",
            ),
            Ok(_) => page(
                "You're signed in",
                "You can close this tab and go back to Pistachio.",
            ),
            Err(error) if error.is::<Cancelled>() && !self.drive => page(
                "Google Drive sends your invitations instead",
                "You can close this tab and go back to Pistachio.",
            ),
            Err(error) if error.is::<Cancelled>() => page(
                "Sign-in cancelled",
                "You can close this tab and go back to Pistachio.",
            ),
            Err(error) => page("Sign-in didn't work", &error.to_string()),
        };
        respond(&mut stream, "200 OK", &page);
        Some(result)
    }
}

/// Google's sign-in page for this client.
pub fn auth_url(
    client: &Client,
    redirect_uri: &str,
    state: &str,
    pkce: &Pkce,
    login_hint: Option<&str>,
) -> String {
    auth_url_with(
        &AuthRequest {
            redirect_uri,
            state,
            pkce,
            login_hint,
            scopes: SCOPES,
            again: false,
        },
        &client.id,
    )
}

struct AuthRequest<'a> {
    redirect_uri: &'a str,
    state: &'a str,
    pkce: &'a Pkce,
    login_hint: Option<&'a str>,
    scopes: &'a [&'a str],
    /// Asking again, in the account just picked (no account chooser).
    again: bool,
}

fn auth_url_with(request: &AuthRequest<'_>, client_id: &str) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("a valid URL");
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", request.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", &request.scopes.join(" "))
            .append_pair("code_challenge", &request.pkce.challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", request.state)
            .append_pair("include_granted_scopes", "true")
            // A refresh token, every time: so Pistachio stays signed in.
            .append_pair("access_type", "offline")
            .append_pair(
                "prompt",
                if request.again {
                    "consent"
                } else {
                    "consent select_account"
                },
            );
        if let Some(hint) = request.login_hint {
            query.append_pair("login_hint", hint);
        }
    }
    url.into()
}

/// Whether Google's redirect says Drive was allowed. Google lists the granted scopes in it;
/// when it doesn't, the token exchange tells instead.
fn drive_granted(url: &url::Url) -> bool {
    url.query_pairs()
        .find(|(key, _)| key == "scope")
        .is_none_or(|(_, scopes)| scopes.split_whitespace().any(|scope| scope == DRIVE_SCOPE))
}

/// The code in Google's redirect, if it is for this sign-in (`state`).
pub fn redirect_result(url: &url::Url, state: &str) -> anyhow::Result<String> {
    let get = |key: &str| {
        url.query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    if get("state").as_deref() != Some(state) {
        bail!("this answer isn't for Pistachio's sign-in; please try again");
    }
    if let Some(error) = get("error") {
        if error == "access_denied" {
            return Err(Cancelled.into());
        }
        bail!("Google said: {error}");
    }
    get("code")
        .filter(|code| !code.is_empty())
        .context("Google's answer had no code")
}

/// The request line's target (`/?code=...`), having read the whole head, so that closing the
/// connection doesn't reset it before the browser reads the page.
fn read_request_target(stream: &TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let target = line.split_whitespace().nth(1)?.to_owned();
    let mut header = String::new();
    while reader.read_line(&mut header).ok()? > 2 {
        header.clear();
    }
    Some(target)
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// The page that asks for Drive again, with the link to Google's page.
fn ask_again_page(url: &str) -> String {
    let link = url.replace('&', "&amp;").replace('"', "&quot;");
    page_html(
        "One more step",
        "Pistachio shares projects through your Google Drive, so it needs Google Drive access. \
         Allow it on Google's page, then come back to Pistachio.",
        &format!("<p><a class=\"button\" href=\"{link}\">Allow Google Drive access</a></p>"),
    )
}

/// The page the browser shows after Google sends it back.
fn page(title: &str, text: &str) -> String {
    page_html(title, text, "")
}

/// `extra` is HTML, put after the text as it is.
fn page_html(title: &str, text: &str, extra: &str) -> String {
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Pistachio</title>\
         <style>body{{font:16px -apple-system,system-ui,sans-serif;display:grid;place-items:center;\
         height:90vh;margin:0;color:#222}}@media(prefers-color-scheme:dark){{body{{background:#1e1e1e;\
         color:#ddd}}}}main{{text-align:center;max-width:480px}}h1{{font-size:22px;font-weight:600}}\
         .button{{display:inline-block;margin-top:8px;padding:10px 18px;border-radius:6px;\
         background:#1a73e8;color:#fff;text-decoration:none;font-weight:500}}</style></head>\
         <body><main><h1>{}</h1><p>{}</p>{extra}</main></body></html>",
        escape(title),
        escape(text)
    )
}

/// What Google's token endpoint gives.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    /// Seconds until `access_token` runs out.
    #[serde(default)]
    pub expires_in: u64,
    /// Only on signing in (not on refreshing).
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// The scopes granted, space-separated: the user may untick Drive on the consent page.
    #[serde(default)]
    pub scope: String,
}

impl Tokens {
    pub fn granted(&self, scope: &str) -> bool {
        self.scope
            .split_whitespace()
            .any(|granted| granted == scope)
    }
}

/// Trades the code from the redirect for tokens.
pub fn exchange(client: &Client, grant: &Grant) -> anyhow::Result<Tokens> {
    let response = http::agent().post(TOKEN_URL).send_form([
        ("code", grant.code.as_str()),
        ("client_id", &client.id),
        ("client_secret", &client.secret),
        ("redirect_uri", &grant.redirect_uri),
        ("grant_type", "authorization_code"),
        ("code_verifier", &grant.verifier),
    ]);
    http::json(response).context("signing in with Google")
}

/// A new access token for `refresh_token`; [`SignedOut`] when Google no longer accepts it.
pub fn refresh(client: &Client, refresh_token: &str) -> anyhow::Result<Tokens> {
    let response = http::agent().post(TOKEN_URL).send_form([
        ("client_id", client.id.as_str()),
        ("client_secret", &client.secret),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ]);
    http::json(response).map_err(|error| {
        if http::api_error(&error).is_some_and(|api| api.reason == "invalid_grant") {
            SignedOut.into()
        } else {
            error
        }
    })
}

/// Tells Google to forget `token` (on signing out). Failing is harmless: the token is dropped
/// either way.
pub fn revoke(token: &str) -> anyhow::Result<()> {
    http::text(http::agent().post(REVOKE_URL).send_form([("token", token)])).map(drop)
}

/// Who signed in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UserInfo {
    #[serde(rename = "emailAddress")]
    pub email: String,
    #[serde(default, rename = "displayName")]
    pub name: String,
}

#[derive(Deserialize)]
struct About {
    user: UserInfo,
}

pub fn user_info(access_token: &str) -> anyhow::Result<UserInfo> {
    let response = http::agent()
        .get(ABOUT_URL)
        .header("Authorization", bearer(access_token))
        .call();
    http::json::<About>(response)
        .map(|about| about.user)
        .context("reading who signed in")
}

pub(crate) fn bearer(access_token: &str) -> String {
    format!("Bearer {access_token}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::io::Read as _;

    fn client() -> Client {
        Client {
            id: "id.apps.googleusercontent.com".into(),
            secret: "secret".into(),
        }
    }

    #[test]
    fn pkce_matches_rfc_7636() {
        let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(
            pkce.challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(Pkce::generate().verifier.len(), 43);
    }

    #[test]
    fn the_sign_in_page_asks_for_drive_and_a_refresh_token() {
        let pkce = Pkce::from_verifier("v".into());
        let url = auth_url(
            &client(),
            "http://127.0.0.1:5000",
            "s",
            &pkce,
            Some("a@b.c"),
        );
        let url = url::Url::parse(&url).unwrap();
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .unwrap()
                .1
                .into_owned()
        };
        assert_eq!(get("client_id"), "id.apps.googleusercontent.com");
        assert_eq!(get("redirect_uri"), "http://127.0.0.1:5000");
        // Drive alone: no checkbox to leave unticked on Google's page.
        assert_eq!(get("scope"), "https://www.googleapis.com/auth/drive");
        assert_eq!(get("prompt"), "consent select_account");
        assert_eq!(get("code_challenge"), pkce.challenge);
        assert_eq!(get("code_challenge_method"), "S256");
        assert_eq!(get("access_type"), "offline");
        assert_eq!(get("login_hint"), "a@b.c");
        assert_eq!(get("state"), "s");
    }

    #[test]
    fn asks_the_signed_in_account_for_gmail_alone() {
        let sign_in = SignIn::start_gmail(&client(), "a@b.c").unwrap();
        let url = url::Url::parse(sign_in.url()).unwrap();
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .unwrap()
                .1
                .into_owned()
        };
        assert_eq!(get("scope"), GMAIL_SEND_SCOPE);
        assert_eq!(get("include_granted_scopes"), "true");
        assert_eq!(get("prompt"), "consent");
        assert_eq!(get("login_hint"), "a@b.c");
    }

    #[test]
    fn reads_the_redirect() {
        let url = |query: &str| url::Url::parse(&format!("http://127.0.0.1/?{query}")).unwrap();
        assert_eq!(redirect_result(&url("state=s&code=c"), "s").unwrap(), "c");
        assert!(redirect_result(&url("state=other&code=c"), "s").is_err());
        assert!(redirect_result(&url("code=c"), "s").is_err());
        let denied = redirect_result(&url("state=s&error=access_denied"), "s").unwrap_err();
        assert!(denied.is::<Cancelled>());
        assert!(redirect_result(&url("state=s&error=server_error"), "s").is_err());
        assert!(redirect_result(&url("state=s"), "s").is_err());
    }

    /// The browser's side: one GET to the port, read to the end.
    fn browse(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: */*\r\n\r\n"
        )
        .unwrap();
        let mut page = String::new();
        stream.read_to_string(&mut page).unwrap();
        page
    }

    #[test]
    fn waits_for_the_browser_and_skips_other_requests() {
        let sign_in = SignIn::start(&client(), None).unwrap();
        let url = url::Url::parse(sign_in.url()).unwrap();
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .unwrap()
                .1
                .into_owned()
        };
        let redirect = url::Url::parse(&get("redirect_uri")).unwrap();
        let port = redirect.port().unwrap();
        let state = get("state");
        let browser = std::thread::spawn(move || {
            let favicon = browse(port, "/favicon.ico");
            // Another page than Google's, guessing the port: it doesn't end the sign-in.
            let forged = browse(port, "/?state=guess&error=access_denied");
            assert!(forged.starts_with("HTTP/1.1 400"));
            let drive = "https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive";
            let page = browse(
                port,
                &format!("/?state={state}&code=the-code&scope={drive}"),
            );
            (favicon, page)
        });
        let grant = sign_in.wait(Duration::from_secs(10), || false).unwrap();
        let (favicon, page) = browser.join().unwrap();
        assert!(favicon.starts_with("HTTP/1.1 404"));
        assert!(page.starts_with("HTTP/1.1 200"));
        assert!(page.contains("You're signed in"));
        assert_eq!(grant.code, "the-code");
        assert_eq!(grant.redirect_uri, format!("http://127.0.0.1:{port}"));
        assert_eq!(
            Pkce::from_verifier(grant.verifier).challenge,
            get("code_challenge")
        );
    }

    #[test]
    fn asks_again_when_drive_was_left_out() {
        let sign_in = SignIn::start(&client(), None).unwrap();
        let url = url::Url::parse(sign_in.url()).unwrap();
        let get = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .unwrap()
                .1
                .into_owned()
        };
        let port = url::Url::parse(&get("redirect_uri"))
            .unwrap()
            .port()
            .unwrap();
        let state = get("state");
        let browser = std::thread::spawn(move || {
            let without = browse(port, &format!("/?state={state}&code=first&scope=email"));
            let drive = "https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive";
            let with = browse(port, &format!("/?state={state}&code=second&scope={drive}"));
            (without, with)
        });
        let grant = sign_in.wait(Duration::from_secs(10), || false).unwrap();
        let (without, with) = browser.join().unwrap();
        assert!(without.contains("One more step"));
        assert!(without.contains("Allow Google Drive access"));
        assert!(without.contains("include_granted_scopes=true"));
        assert!(with.contains("You're signed in"));
        assert_eq!(grant.code, "second");
    }

    #[test]
    fn reads_who_signed_in_from_drive() {
        let about: About = serde_json::from_str(
            r#"{"user": {"displayName": "Ada", "emailAddress": "ada@example.com"}}"#,
        )
        .unwrap();
        assert_eq!(about.user.email, "ada@example.com");
        assert_eq!(about.user.name, "Ada");
    }

    #[test]
    fn stops_waiting_when_cancelled() {
        let sign_in = SignIn::start(&client(), None).unwrap();
        let error = sign_in.wait(Duration::from_secs(10), || true).unwrap_err();
        assert!(error.is::<Cancelled>());
    }

    #[test]
    fn tells_granted_scopes() {
        let tokens: Tokens = serde_json::from_str(
            r#"{"access_token": "a", "expires_in": 3599, "refresh_token": "r",
                "scope": "openid https://www.googleapis.com/auth/drive", "token_type": "Bearer"}"#,
        )
        .unwrap();
        assert!(tokens.granted(DRIVE_SCOPE));
        assert!(!tokens.granted("email"));
        assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
    }

    #[test]
    fn escapes_the_page() {
        assert!(page("a", "<b>").contains("&lt;b&gt;"));
    }
}
