//! The HTML preview's only message to the app: "open this link in the browser".
//!
//! Page scripts are untrusted and can post IPC messages themselves. The
//! initialization script, which runs before any page script, keeps its own
//! reference to the IPC function and a per-WebView random token in a closure
//! the page cannot reach, and sends the token only for trusted clicks on
//! links. Messages without the token are ignored.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};

/// A fresh random token for one WebView.
pub fn new_token() -> String {
    // Each `RandomState` has fresh keys, seeded from the OS once per thread.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let mut halves = [0u64; 2];
    for half in &mut halves {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        *half = hasher.finish();
    }
    format!("{:016x}{:016x}", halves[0], halves[1])
}

/// The script to run before page scripts, for `token`.
pub fn script(token: &str) -> String {
    // Everything the listener calls is captured now, before page scripts can replace it.
    format!(
        r#"(() => {{
  const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.ipc;
  if (!handler) return;
  const post = handler.postMessage.bind(handler);
  const closest = Element.prototype.closest;
  const isElement = (value) => value instanceof Element;
  const Url = URL;
  const token = "{token}";
  window.addEventListener('click', (event) => {{
    if (!event.isTrusted || !isElement(event.target)) return;
    const anchor = closest.call(event.target, 'a[href]');
    if (!anchor) return;
    const url = new Url(anchor.href, document.baseURI);
    if (url.protocol === 'http:' || url.protocol === 'https:' || url.protocol === 'mailto:') {{
      event.preventDefault();
      post(token + '\nopen\n' + url.href);
    }}
  }}, true);
}})();"#
    )
}

/// The URL to open, if `body` is a genuine request for an http(s) or mailto link.
pub fn parse_open<'a>(body: &'a str, token: &str) -> Option<&'a str> {
    let url = body.strip_prefix(token)?.strip_prefix("\nopen\n")?;
    let web =
        url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:");
    (web && !url.contains('\n')).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_hex() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn accepts_only_the_token_and_web_links() {
        let token = new_token();
        let open = |url: &str| format!("{token}\nopen\n{url}");
        assert_eq!(
            parse_open(&open("https://example.com/a?b"), &token),
            Some("https://example.com/a?b")
        );
        assert_eq!(
            parse_open(&open("http://example.com"), &token),
            Some("http://example.com")
        );
        assert_eq!(
            parse_open(&open("mailto:a@example.com"), &token),
            Some("mailto:a@example.com")
        );
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "neuedit://localhost/x",
            "HTTPS://x",
            "",
        ] {
            assert_eq!(parse_open(&open(url), &token), None, "{url}");
        }
        assert_eq!(parse_open("open\nhttps://example.com", &token), None);
        assert_eq!(
            parse_open(&format!("{}\nopen\nhttps://x", new_token()), &token),
            None
        );
        assert_eq!(
            parse_open(&format!("{token}\nopen\nhttps://x\nmore"), &token),
            None
        );
    }

    #[test]
    fn script_embeds_the_token_once() {
        let token = new_token();
        let script = script(&token);
        assert_eq!(script.matches(&token).count(), 1);
        assert!(script.contains("isTrusted"));
    }
}
