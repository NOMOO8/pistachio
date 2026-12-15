//! Errors as people read them: what went wrong in a few words, the server's own message, and the
//! raw text pi gave for whoever wants it.
//!
//! pi passes a provider's failure on as it came: `400: {"message":"…","type":…}`,
//! `OpenAI API error (429): …`, `Connection error.: connect ECONNREFUSED 127.0.0.1:11434`.

use serde_json::Value;

/// The longest message shown; the raw text has all of it.
const LONGEST_MESSAGE: usize = 300;

/// An error, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorText {
    /// What went wrong, in a few words: "The server refused the request (400)".
    pub title: String,
    /// What the server or pi said about it, in plain words when it is a known case.
    pub message: Option<String>,
    /// The text as pi gave it.
    pub raw: String,
}

impl ErrorText {
    /// Whether the raw text says something the title and message don't.
    pub fn says_more(&self) -> bool {
        let raw = squeeze(&self.raw);
        raw != squeeze(&self.title)
            && self
                .message
                .as_deref()
                .is_none_or(|message| raw != squeeze(message))
            && raw != squeeze(&self.line())
    }

    /// Title and message on one line.
    pub fn line(&self) -> String {
        match &self.message {
            Some(message) => format!("{}: {message}", self.title.trim_end_matches('.')),
            None => self.title.clone(),
        }
    }
}

/// Reads an error pi gave.
pub fn describe(text: &str) -> ErrorText {
    let raw = text.trim().to_owned();
    let (title, message) = parts(&raw);
    ErrorText {
        title,
        message: message.map(|message| shorten(&message)),
        raw,
    }
}

fn parts(text: &str) -> (String, Option<String>) {
    // What pi or Pistachio says before a provider's error.
    for wrapper in ["Retrying failed", "Compaction failed", "pi stopped"] {
        if let Some(rest) = text
            .strip_prefix(wrapper)
            .and_then(|rest| rest.strip_prefix(": "))
        {
            let inner = describe(rest);
            return (wrapper.to_owned(), Some(inner.line()));
        }
    }
    if let Some(rest) = text.strip_prefix("Extension error in ")
        && let Some((place, error)) = rest.split_once("): ")
    {
        let path = place.rsplit_once(" (").map_or(place, |(path, _)| path);
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let first = error.lines().next().unwrap_or(error).trim();
        return (
            "An extension failed".to_owned(),
            Some(format!("{name}: {first}")),
        );
    }
    if let Some(found) = connection(text) {
        return found;
    }
    if let Some((status, body)) = status(text) {
        return provider(status, body);
    }
    // Something else: its first line, and the rest in the details.
    let first = text.lines().next().unwrap_or(text).trim();
    (first.to_owned(), None)
}

/// `400: body`, `400 message`, `OpenAI API error (400): body`.
fn status(text: &str) -> Option<(u16, &str)> {
    let code = |digits: &str| {
        (digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| digits.parse::<u16>().ok())
            .flatten()
            .filter(|code| (400..600).contains(code))
    };
    if let Some(found) = text.get(..3).and_then(code) {
        let rest = &text[3..];
        let body = rest.strip_prefix(':').or_else(|| rest.strip_prefix(' '))?;
        return Some((found, body.trim()));
    }
    let first = text.lines().next().unwrap_or(text);
    let open = first.find(" (")?;
    let found = code(first.get(open + 2..open + 5)?)?;
    let body = text.get(open + 5..)?.strip_prefix("):")?;
    Some((found, body.trim()))
}

fn provider(status: u16, body: &str) -> (String, Option<String>) {
    let message = server_message(body);
    let lower = message.as_deref().unwrap_or("").to_lowercase();
    let too_long = [
        "context length",
        "context window",
        "too many tokens",
        "prompt is too long",
    ]
    .iter()
    .any(|words| lower.contains(words));
    let title = if too_long {
        "The conversation is too long for this model"
    } else {
        match status {
            401 => "The key was not accepted",
            403 => "Not allowed",
            404 => "Not found",
            408 => "The server did not answer in time",
            429 => "Too many requests",
            500..=599 => "The server had a problem",
            _ => "The server refused the request",
        }
    };
    let message = message.map(|message| known(&message).unwrap_or(message));
    (format!("{title} ({status})"), message)
}

/// The message in a server's reply: from its JSON, or the text itself; a web page says none.
fn server_message(body: &str) -> Option<String> {
    let body = body.trim();
    if body.starts_with('<') || body.contains("status code (no body)") {
        return None;
    }
    let message = match serde_json::from_str::<Value>(body) {
        Ok(value) => [
            "/error/message",
            "/error",
            "/message",
            "/detail",
            "/error/metadata/raw",
        ]
        .iter()
        .find_map(|pointer| value.pointer(pointer).and_then(Value::as_str))
        .map(str::to_owned)?,
        Err(_) if body.starts_with(['{', '[']) => return None,
        Err(_) => body.to_owned(),
    };
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty()).then_some(line)
}

/// A known message in plain words.
fn known(message: &str) -> Option<String> {
    let model = message.strip_suffix(" does not support tools")?;
    Some(format!(
        "{} can't use tools, and pi needs a model that can. Pick another model.",
        short_model(model)
    ))
}

/// `registry.ollama.ai/library/gpt2_35m_chat:latest` as `gpt2_35m_chat`.
fn short_model(model: &str) -> &str {
    let name = model.trim().rsplit('/').next().unwrap_or(model);
    name.strip_suffix(":latest").unwrap_or(name)
}

/// A server that could not be reached: what pi's connection error says.
fn connection(text: &str) -> Option<(String, Option<String>)> {
    let after = |code: &str| {
        text.split_once(code).map(|(_, rest)| {
            rest.split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches([')', '.', ','])
                .to_owned()
        })
    };
    let message = if let Some(address) = after("ECONNREFUSED").filter(|a| !a.is_empty()) {
        let hint = match address.rsplit(':').next() {
            Some("11434") => " Is Ollama running?",
            Some("1234") => " Is LM Studio running?",
            _ => "",
        };
        Some(format!("Nothing answers at {address}.{hint}"))
    } else if let Some(host) = after("ENOTFOUND").filter(|host| !host.is_empty()) {
        Some(format!("No server is found at {host}."))
    } else if text.contains("ETIMEDOUT") || text.contains("UND_ERR_CONNECT_TIMEOUT") {
        Some("The server did not answer in time.".to_owned())
    } else if text.contains("ECONNRESET") {
        Some("The connection was cut.".to_owned())
    } else if text.starts_with("Connection error") || text.starts_with("fetch failed") {
        None
    } else {
        return None;
    };
    Some(("Can't reach the server".to_owned(), message))
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(LONGEST_MESSAGE) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

fn squeeze(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::describe;

    fn read(text: &str) -> (String, Option<String>, bool) {
        let error = describe(text);
        let more = error.says_more();
        (error.title, error.message, more)
    }

    #[test]
    fn a_model_without_tools() {
        assert_eq!(
            read(
                r#"400: {"message":"registry.ollama.ai/library/gpt2_35m_chat:latest does not support tools","type":"invalid_request_error","param":null,"code":null}"#
            ),
            (
                "The server refused the request (400)".to_owned(),
                Some(
                    "gpt2_35m_chat can't use tools, and pi needs a model that can. Pick another \
                     model."
                        .to_owned()
                ),
                true
            )
        );
    }

    #[test]
    fn a_provider_with_its_name() {
        assert_eq!(
            read(r#"OpenAI API error (429): {"error":{"message":"Rate limit reached for gpt-5"}}"#),
            (
                "Too many requests (429)".to_owned(),
                Some("Rate limit reached for gpt-5".to_owned()),
                true
            )
        );
        assert_eq!(
            read("401 Incorrect API key provided"),
            (
                "The key was not accepted (401)".to_owned(),
                Some("Incorrect API key provided".to_owned()),
                true
            )
        );
        assert_eq!(
            read("502: <html><body>Bad gateway</body></html>"),
            ("The server had a problem (502)".to_owned(), None, true)
        );
        assert_eq!(
            read(
                r#"400: {"error":{"message":"This model's maximum context length is 8192 tokens"}}"#
            )
            .0,
            "The conversation is too long for this model (400)"
        );
    }

    #[test]
    fn a_server_that_is_not_there() {
        assert_eq!(
            read("Connection error.: connect ECONNREFUSED 127.0.0.1:11434 (ECONNREFUSED)"),
            (
                "Can't reach the server".to_owned(),
                Some("Nothing answers at 127.0.0.1:11434. Is Ollama running?".to_owned()),
                true
            )
        );
        assert_eq!(
            read("Connection error."),
            ("Can't reach the server".to_owned(), None, true)
        );
        assert_eq!(
            read("fetch failed: getaddrinfo ENOTFOUND spark.local"),
            (
                "Can't reach the server".to_owned(),
                Some("No server is found at spark.local.".to_owned()),
                true
            )
        );
    }

    #[test]
    fn notices() {
        assert_eq!(
            read("pi is not running."),
            ("pi is not running.".to_owned(), None, false)
        );
        assert_eq!(
            read("Retrying failed: 503: Service Unavailable"),
            (
                "Retrying failed".to_owned(),
                Some("The server had a problem (503): Service Unavailable".to_owned()),
                true
            )
        );
        assert_eq!(
            read(
                "Extension error in /Users/me/.pi/agent/extensions/web.ts (turn_end): boom\n  at x"
            ),
            (
                "An extension failed".to_owned(),
                Some("web.ts: boom".to_owned()),
                true
            )
        );
        assert_eq!(
            read("Validation failed for tool \"bash\":\n- command: required"),
            (
                "Validation failed for tool \"bash\":".to_owned(),
                None,
                true
            )
        );
    }
}
