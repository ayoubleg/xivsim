//! Relay address as the browser transport needs it (the page can only speak `ws(s)://`, and `http(s)://` for `fetch`).

/// `(ws base, http base)` of a relay address typed as `ws://h:p/`, `wss://h/`, `http(s)://h:p` or a bare `h:p`.
pub fn bases(server: &str) -> (String, String) {
    let s = server.trim().trim_end_matches('/');
    let (secure, rest) = if let Some(r) = s.strip_prefix("wss://").or_else(|| s.strip_prefix("https://")) {
        (true, r)
    } else {
        (false, s.strip_prefix("ws://").or_else(|| s.strip_prefix("http://")).unwrap_or(s))
    };
    let (w, h) = if secure { ("wss", "https") } else { ("ws", "http") };
    (format!("{w}://{rest}"), format!("{h}://{rest}"))
}

/// Percent-encoding of a query value.
pub fn pct(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases_of_every_spelling() {
        assert_eq!(bases("ws://127.0.0.1:8787/"), ("ws://127.0.0.1:8787".into(), "http://127.0.0.1:8787".into()));
        assert_eq!(bases(" 10.0.0.2:9 "), ("ws://10.0.0.2:9".into(), "http://10.0.0.2:9".into()));
        assert_eq!(bases("wss://relay.example"), ("wss://relay.example".into(), "https://relay.example".into()));
        assert_eq!(bases("https://r.example/x"), ("wss://r.example/x".into(), "https://r.example/x".into()));
    }

    #[test]
    fn percent() {
        assert_eq!(pct("Waju 2"), "Waju%202");
    }
}
