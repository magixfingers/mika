//! Sends attention alerts to an ntfy topic, so they reach the user's iPhone
//! and, from there, their Apple Watch. Off unless the user turns it on.
//!
//! Only the agent, its state and the folder leave the Mac: never prompts,
//! code, tool names or what a permission request wants to run.

use std::io::Read;
use std::thread;
use std::time::Duration;

use crate::status::AgentState;

/// How long one push may take before it's given up on.
pub const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_TOPIC: usize = 64;
const TOPIC_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// One ntfy message.
#[derive(Debug, Clone, PartialEq)]
pub struct Push {
    pub title: String,
    pub body: String,
    /// ntfy priority, 1 (min) to 5 (urgent).
    pub priority: u8,
    /// ntfy tags; a known emoji name shows as an icon.
    pub tags: &'static str,
}

/// The push for a session that just reached `state`, or None for states
/// that don't call for the user.
pub fn push_for(agent: &str, state: AgentState, folder: &str) -> Option<Push> {
    let label = if agent == "codex" { "Codex" } else { "Claude Code" };
    let (title, priority, tags) = match state {
        AgentState::Waiting => (format!("{label} needs you"), 5, "rotating_light"),
        AgentState::Done => (format!("{label} finished"), 3, "white_check_mark"),
        AgentState::Turn => (format!("{label}: your turn"), 3, "speech_balloon"),
        _ => return None,
    };
    Some(Push { title, body: folder.to_string(), priority, tags })
}

/// Keeps only the characters ntfy allows in a topic name.
pub fn clean_topic(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(MAX_TOPIC)
        .collect()
}

/// A fresh, unguessable topic name: anyone who knows it can read the topic.
pub fn random_topic() -> String {
    let mut bytes = [0u8; 22];
    if let Err(err) = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
        // Not expected on macOS; fall back to the clock so the name still varies.
        eprintln!("mika: no random source for the ntfy topic: {err}");
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (nanos >> ((i % 16) * 8)) as u8 ^ (i as u8).wrapping_mul(97);
        }
    }
    let suffix: String = bytes.iter().map(|b| TOPIC_CHARS[*b as usize % TOPIC_CHARS.len()] as char).collect();
    format!("mika-{suffix}")
}

/// The URL to post to, or None when the server isn't http(s) or the topic
/// has characters ntfy won't take.
pub fn topic_url(server: &str, topic: &str) -> Option<String> {
    let server = server.trim().trim_end_matches('/');
    let web = server.starts_with("https://") || server.starts_with("http://");
    (web && !topic.is_empty() && clean_topic(topic) == topic).then(|| format!("{server}/{topic}"))
}

/// Posts one push and waits for the answer.
pub fn send(server: &str, topic: &str, push: &Push, timeout: Duration) -> Result<(), String> {
    let url = topic_url(server, topic).ok_or("the ntfy server or topic isn't valid")?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(true)
        .build()
        .into();
    agent
        .post(&url)
        .header("Title", &push.title)
        .header("Priority", &push.priority.to_string())
        .header("Tags", push.tags)
        .send(push.body.as_str())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Sends on its own thread, so a slow or missing server never holds up an alert.
pub fn send_in_background(server: String, topic: String, push: Push) {
    thread::spawn(move || {
        if let Err(err) = send(&server, &topic, &push, TIMEOUT) {
            eprintln!("mika: ntfy push failed: {err}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::AgentState;
    use std::time::Duration;

    #[test]
    fn maps_states_to_pushes() {
        let p = push_for("claude", AgentState::Waiting, "~/dev/mika").unwrap();
        assert_eq!((p.title.as_str(), p.body.as_str(), p.priority), ("Claude Code needs you", "~/dev/mika", 5));
        assert_eq!(p.tags, "rotating_light");
        let done = push_for("codex", AgentState::Done, "x").unwrap();
        assert_eq!((done.title.as_str(), done.priority), ("Codex finished", 3));
        assert_eq!(push_for("claude", AgentState::Turn, "x").unwrap().title, "Claude Code: your turn");
        assert!(push_for("claude", AgentState::Working, "x").is_none());
        assert!(push_for("claude", AgentState::Idle, "x").is_none());
    }

    #[test]
    fn topics_are_safe() {
        assert_eq!(clean_topic("my topic/🚀-1"), "mytopic-1");
        assert_eq!(clean_topic(&"a".repeat(100)).len(), 64);
        let t = random_topic();
        assert!(t.starts_with("mika-") && t.len() == 27 && clean_topic(&t) == t, "{t}");
        assert_ne!(random_topic(), random_topic());
    }

    #[test]
    fn builds_urls_only_for_valid_input() {
        assert_eq!(topic_url("https://ntfy.sh/", "abc").as_deref(), Some("https://ntfy.sh/abc"));
        assert_eq!(topic_url("http://10.0.0.2:8080", "abc").as_deref(), Some("http://10.0.0.2:8080/abc"));
        assert!(topic_url("ftp://x", "abc").is_none());
        assert!(topic_url("https://ntfy.sh", "a b").is_none());
        assert!(topic_url("https://ntfy.sh", "").is_none());
    }

    #[test]
    fn posts_headers_and_body() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        let seen = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let header = |name: &'static str| {
                req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.to_string()).unwrap_or_default()
            };
            let got = (req.method().to_string(), req.url().to_string(), header("Title"), header("Priority"), header("Tags"));
            let mut body = String::new();
            req.as_reader().read_to_string(&mut body).unwrap();
            req.respond(tiny_http::Response::empty(200)).unwrap();
            (got, body)
        });
        let push = push_for("claude", AgentState::Waiting, "~/m").unwrap();
        assert_eq!(send(&format!("http://{addr}"), "t1", &push, Duration::from_secs(2)), Ok(()));
        let ((method, url, title, priority, tags), body) = seen.join().unwrap();
        assert_eq!((method.as_str(), url.as_str()), ("POST", "/t1"));
        assert_eq!((title.as_str(), priority.as_str(), tags.as_str()), ("Claude Code needs you", "5", "rotating_light"));
        assert_eq!(body, "~/m");
    }

    #[test]
    fn unreachable_server_fails_fast() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let push = push_for("codex", AgentState::Done, "x").unwrap();
        let started = std::time::Instant::now();
        assert!(send(&format!("http://127.0.0.1:{port}"), "t", &push, Duration::from_secs(2)).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn rejects_invalid_targets_without_a_request() {
        let push = push_for("codex", AgentState::Done, "x").unwrap();
        assert!(send("ftp://nope", "t", &push, Duration::from_secs(1)).is_err());
    }
}
