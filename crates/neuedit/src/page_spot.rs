//! Finding a place in an HTML page by the text a reader sees there (`ne_core::anchor`),
//! for switching between the source and the rendered view. The scripts run in the page
//! only when the user switches, but for [`INPUT_WATCH`], which notes when the user last
//! scrolled, clicked or typed there; what they read or answer is the page's, so the
//! answer is checked before use and the snippet sent in is a JSON string, never script.

use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use futures::channel::oneshot;
use gpui_webview::WebView;
use ne_core::anchor::{SNIPPET_CHARS, TextAnchor};
use serde::Deserialize;

/// The page's text as `ne_core::anchor::VisibleText` builds it from the source, with
/// the text node and offset each UTF-16 unit came from.
const PAGE_TEXT: &str = r#"
const pageText = () => {
  const hidden = new Set(['SCRIPT', 'STYLE', 'TEMPLATE', 'NOSCRIPT', 'TITLE']);
  const root = document.body || document.documentElement;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      for (let parent = node.parentNode; parent; parent = parent.parentNode) {
        if (parent.nodeName && hidden.has(parent.nodeName.toUpperCase())) {
          return NodeFilter.FILTER_REJECT;
        }
      }
      return NodeFilter.FILTER_ACCEPT;
    },
  });
  let text = '';
  const at = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    let offset = 0;
    for (const c of node.data) {
      if (/\s/.test(c)) {
        if (!text.endsWith(' ')) {
          text += ' ';
          at.push([node, offset]);
        }
      } else {
        text += c;
        for (let unit = 0; unit < c.length; unit++) at.push([node, offset + unit]);
      }
      offset += c.length;
    }
  }
  return { text, at };
};
const charRect = (node, offset) => {
  const range = document.createRange();
  range.setStart(node, offset);
  range.setEnd(node, Math.min(offset + 1, node.length));
  const rect = range.getBoundingClientRect();
  if (rect.height || !node.parentElement) return rect;
  return node.parentElement.getBoundingClientRect();
};
const scrollable = () => Math.max(0, document.documentElement.scrollHeight - innerHeight);
const SHOWN = '__neuEditShownScrollY';
const INPUT = '__neuEditInput'; // INPUT_WATCH sets it
"#;

/// Run in each page as it starts: notes the time (`Date.now()`) the user last used the
/// wheel, a mouse button, a key or touch in the page. The page's own scripts could
/// change it; that only moves when a scroll gives way.
pub const INPUT_WATCH: &str = r#"(() => {
  const note = (event) => { if (event.isTrusted) window.__neuEditInput = Date.now(); };
  for (const type of ['wheel', 'mousedown', 'pointerdown', 'keydown', 'touchstart']) {
    addEventListener(type, note, { capture: true, passive: true });
  }
})();"#;

/// Now, as the page's `Date.now()` counts: a scroll asked for now gives way to the
/// user's input after it.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0., |since| since.as_millis() as f64)
}

/// Where the reader is in the page: the place at the top of the window, how far down
/// the window it shows (0 to 1), and how far down the page the window is (0 to 1, for
/// when the place cannot be named).
#[derive(Debug, Clone, PartialEq)]
pub struct PageSpot {
    pub anchor: Option<TextAnchor>,
    pub frac: f32,
    pub ratio: f64,
    /// The page is where [`scroll_to`] last put it: the reader has not scrolled since.
    pub unmoved: bool,
}

#[derive(Deserialize)]
struct Answer {
    snippet: Option<String>,
    nth: Option<f64>,
    frac: f64,
    ratio: f64,
    #[serde(default)]
    unmoved: bool,
}

/// Ask the page where the reader is. Resolves to `None` if the page does not say.
pub fn spot(webview: &WebView) -> oneshot::Receiver<Option<PageSpot>> {
    let script = format!(
        r#"(() => {{
{PAGE_TEXT}
  const page = pageText();
  const answer = {{ snippet: null, nth: null, frac: 0, ratio: scrollable() ? scrollY / scrollable() : 0, unmoved: window[SHOWN] === scrollY }};
  let index = -1;
  const caret = document.caretRangeFromPoint ? document.caretRangeFromPoint(innerWidth / 2, 4) : null;
  if (caret && caret.startContainer.nodeType === Node.TEXT_NODE) {{
    index = page.at.findIndex(([node, offset]) => node === caret.startContainer && offset >= caret.startOffset);
  }}
  if (index < 0) {{
    // The first text node reaching into the window (one layout query per node).
    let last = null;
    for (let at = 0; at < page.at.length; at++) {{
      const node = page.at[at][0];
      if (node === last) continue;
      last = node;
      const range = document.createRange();
      range.selectNodeContents(node);
      if (range.getBoundingClientRect().bottom > 0) {{
        index = at;
        break;
      }}
    }}
  }}
  while (index >= 0 && index < page.text.length && page.text[index] === ' ') index++;
  if (index >= 0 && index < page.text.length) {{
    const snippet = Array.from(page.text.slice(index, index + {chars} * 2)).slice(0, {chars}).join('').trimEnd();
    let nth = 0;
    for (let found = page.text.indexOf(snippet); found >= 0 && found < index; found = page.text.indexOf(snippet, found + 1)) nth++;
    const [node, offset] = page.at[index];
    answer.snippet = snippet;
    answer.nth = nth;
    answer.frac = Math.min(1, Math.max(0, charRect(node, offset).top / innerHeight));
  }}
  return JSON.stringify(answer);
}})()"#,
        chars = SNIPPET_CHARS,
    );
    let (sender, receiver) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let asked = webview
        .raw()
        .evaluate_script_with_callback(&script, move |json| {
            let sender = sender.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(sender) = sender {
                let _ = sender.send(parse_spot(&json));
            }
        });
    if let Err(error) = asked {
        eprintln!("cannot ask the page where the reader is: {error}");
    }
    receiver
}

/// Scroll the page so `anchor`'s place shows `frac` of the way down the window; if
/// the page does not hold it, to `ratio` of the way down the page. With `at_top`, to the
/// page's top instead if the place shows there. Not if the user has
/// used the page since `asked` ([`now`]): their place is theirs.
pub fn scroll_to(
    webview: &WebView,
    anchor: Option<&TextAnchor>,
    ratio: f64,
    frac: f32,
    at_top: bool,
    asked: f64,
) {
    let (snippet, nth) = anchor.map_or((String::new(), 0), |anchor| {
        (anchor.snippet.clone(), anchor.nth)
    });
    // A JSON string is a JavaScript string literal: the page's text cannot become script.
    let snippet = serde_json::to_string(&snippet).unwrap_or_else(|_| "\"\"".into());
    let ratio = if ratio.is_finite() {
        ratio.clamp(0., 1.)
    } else {
        0.
    };
    let frac = if frac.is_finite() {
        frac.clamp(0., 1.)
    } else {
        0.
    };
    let script = format!(
        r#"(() => {{
{PAGE_TEXT}
  const snippet = {snippet}, nth = {nth}, ratio = {ratio}, frac = {frac}, atTop = {at_top}, asked = {asked};
  const used = () => (window[INPUT] || 0) > asked;
  if (used()) return;
  // After a reload the browser puts the old scroll position back; go after it.
  requestAnimationFrame(() => requestAnimationFrame(() => {{
    if (used()) return;
    let y = null, height = 0;
    if (snippet) {{
      const page = pageText();
      let found = -1;
      let count = 0;
      for (let at = page.text.indexOf(snippet); at >= 0; at = page.text.indexOf(snippet, at + 1)) {{
        found = at;
        if (count++ === nth) break;
      }}
      if (found >= 0) {{
        const rect = charRect(...page.at[found]);
        if (rect.height) [y, height] = [rect.top + scrollY, rect.height];
      }}
    }}
    if (y === null) y = ratio * scrollable() + frac * innerHeight;
    scrollTo(scrollX, atTop && y + height <= innerHeight ? 0 : Math.max(0, y - frac * innerHeight));
    window[SHOWN] = scrollY;
  }}));
}})()"#
    );
    if let Err(error) = webview.raw().evaluate_script(&script) {
        eprintln!("cannot scroll the page: {error}");
    }
}

/// Scroll the page to `scroll`, unless the user has used it since `asked` ([`now`]).
pub fn scroll_back(webview: &WebView, (x, y): (f64, f64), asked: f64) {
    let script = format!(
        r#"(() => {{
  if ((window.__neuEditInput || 0) <= {asked}) scrollTo({x}, {y});
}})()"#
    );
    if let Err(error) = webview.raw().evaluate_script(&script) {
        eprintln!("cannot scroll the page: {error}");
    }
}

/// The page's answer, checked: numbers in range, a snippet no longer than one.
fn parse_spot(json: &str) -> Option<PageSpot> {
    // The callback gets the script's value as JSON: here a JSON string holding JSON.
    let inner: String = serde_json::from_str(json).ok()?;
    let answer: Answer = serde_json::from_str(&inner).ok()?;
    let in_range = |value: f64| value.is_finite().then(|| value.clamp(0., 1.));
    let anchor = match (answer.snippet, answer.nth) {
        (Some(snippet), Some(nth))
            if !snippet.is_empty()
                && snippet.chars().count() <= SNIPPET_CHARS
                && nth.is_finite()
                && (0. ..=1e7).contains(&nth) =>
        {
            Some(TextAnchor {
                snippet,
                nth: nth as usize,
            })
        }
        _ => None,
    };
    Some(PageSpot {
        anchor,
        frac: in_range(answer.frac)? as f32,
        ratio: in_range(answer.ratio)?,
        unmoved: answer.unmoved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(inner: &str) -> String {
        serde_json::to_string(inner).unwrap()
    }

    #[test]
    fn reads_the_page_answer() {
        let json =
            answer(r#"{"snippet":"見出し 2","nth":1,"frac":0.25,"ratio":0.5,"unmoved":true}"#);
        let spot = parse_spot(&json).unwrap();
        assert_eq!(
            spot.anchor,
            Some(TextAnchor {
                snippet: "見出し 2".into(),
                nth: 1
            })
        );
        assert_eq!((spot.frac, spot.ratio, spot.unmoved), (0.25, 0.5, true));
    }

    #[test]
    fn a_page_without_text_still_gives_its_position() {
        let json = answer(r#"{"snippet":null,"nth":null,"frac":0,"ratio":0.3}"#);
        let spot = parse_spot(&json).unwrap();
        assert_eq!(spot.anchor, None);
        assert_eq!(spot.ratio, 0.3);
    }

    #[test]
    fn refuses_an_answer_out_of_shape() {
        let long = "x".repeat(SNIPPET_CHARS + 1);
        let json = answer(&format!(
            r#"{{"snippet":"{long}","nth":0,"frac":0,"ratio":0}}"#
        ));
        assert_eq!(parse_spot(&json).unwrap().anchor, None);
        let json = answer(r#"{"snippet":"a","nth":-1,"frac":0,"ratio":0}"#);
        assert_eq!(parse_spot(&json).unwrap().anchor, None);
        assert_eq!(parse_spot("not json"), None);
        assert_eq!(parse_spot(&answer("{}")), None);
    }
}
