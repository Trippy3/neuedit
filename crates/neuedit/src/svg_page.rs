//! An SVG shown by WebKit, which draws what browsers draw.
//!
//! The SVG is the `<img>` of a page of our own (`assets/svg-page`). As an image it runs no
//! script and loads nothing, neither files nor from the network. The page is given two things
//! only, itself and that SVG: no file is ever read for it.

use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use futures::channel::oneshot;
use gpui_kit::{App, Window};
use gpui_webview::WebView;
use ne_core::picture::Size;
use ne_core::shortcut::Shortcut;
use ne_core::{bridge, serve};
use serde_json::{Value, json};
use wry::http::{Request, Response, StatusCode, header};

use crate::html::{self, PageBytes, Preview};
use crate::picture::written::Fault;
use crate::timing;
use crate::workspace::tip;

const PAGE: &str = include_str!("../assets/svg-page/page.html");
const SCRIPT: &str = include_str!("../assets/svg-page/page.js");
/// For the SVG itself, should it ever be more than an image.
const SVG_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; \
    font-src data:; sandbox";

/// What the page tells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Told {
    /// The SVG it was asked to show is shown.
    Drawn,
    /// It is not. One shown before still is.
    Failed,
    Placed(Place),
}

/// Where the picture is, for the status line and to show it so in another window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// What the reader chose. `None` fits.
    chosen: Option<f64>,
    corner: Option<(f64, f64)>,
    pub zoom: f64,
}

impl Told {
    fn parse(message: &str) -> Option<Self> {
        let words: Vec<&str> = message.split(' ').collect();
        let number = |word: &str| word.parse().ok().filter(|number: &f64| number.is_finite());
        match words[..] {
            ["drawn"] => Some(Self::Drawn),
            ["failed"] => Some(Self::Failed),
            ["place", chosen, x, y, zoom] => Some(Self::Placed(Place {
                chosen: match chosen {
                    "fit" => None,
                    chosen => Some(number(chosen)?),
                },
                corner: match (x, y) {
                    ("none", "none") => None,
                    (x, y) => Some((number(x)?, number(y)?)),
                },
                zoom: number(zoom)?,
            })),
            _ => None,
        }
    }
}

/// What the user is told instead of the picture.
pub fn reason(fault: &Fault) -> String {
    let told = fault.refusal.told();
    match fault.line {
        Some(line) => format!("{told}（{line} 行目に誤りがあります）"),
        None => told.into(),
    }
}

/// What the page is to show: the size of the picture, or why there is none.
fn asked(checked: &Result<Size, Fault>) -> (Value, String) {
    match checked {
        Ok(Size { width, height }) => (
            json!({ "width": width, "height": height }),
            // Should WebKit not take it.
            "この画像は表示できません".into(),
        ),
        Err(fault) => (Value::Null, reason(fault)),
    }
}

/// A command for the page.
pub enum Do<'a> {
    /// Take the SVG as it is now.
    Show(&'a Result<Size, Fault>),
    Step {
        larger: bool,
    },
    Fit,
    OwnSize,
    /// A key pressed while the page does not have the keyboard, by its name in a page.
    Key {
        name: &'a str,
        shift: bool,
    },
}

pub fn tell(webview: &WebView, what: Do) {
    let call = match what {
        Do::Show(checked) => {
            let (size, reason) = asked(checked);
            format!("show({size}, {})", json!(reason))
        }
        Do::Step { larger } => format!("step({larger})"),
        Do::Fit => "fit()".into(),
        Do::OwnSize => "own()".into(),
        Do::Key { name, shift } => format!("key({}, {shift})", json!(name)),
    };
    if let Err(error) = webview.raw().evaluate_script(&format!("svgPage.{call}")) {
        eprintln!("cannot tell the page of the SVG: {error}");
    }
}

/// The page, which starts by showing what was `checked`, at `place`.
fn page(checked: &Result<Size, Fault>, place: Option<Place>, nonce: &str) -> String {
    let (next, reason) = asked(checked);
    let start = json!({
        "next": next,
        "reason": reason,
        "tips": {
            "smaller": tip("縮小", Shortcut::ZoomOut),
            "larger": tip("拡大", Shortcut::ZoomIn),
            "own": tip("実際のサイズ", Shortcut::OwnSize),
            "fit": tip(crate::picture_view::fit_name(), Shortcut::ZoomToFit),
        },
        "at": place.map(|place| json!({
            "zoom": place.chosen,
            "corner": place.corner.map(|(x, y)| json!({ "x": x, "y": y })),
        })),
    });
    // So that nothing in it ends the script.
    let start = start.to_string().replace('<', "\\u003c");
    PAGE.replace("NONCE", nonce)
        .replacen("SCRIPT", SCRIPT, 1)
        .replacen("START", &start, 1)
}

fn page_csp(nonce: &str) -> String {
    format!(
        "default-src 'none'; img-src {}:; script-src 'nonce-{nonce}'; \
         style-src 'nonce-{nonce}'; base-uri 'none'; form-action 'none'",
        serve::SCHEME
    )
}

/// A page showing `svg`, which was `checked`, and what the page tells.
pub fn build(
    svg: PageBytes,
    checked: &Result<Size, Fault>,
    place: Option<Place>,
    dark: bool,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<(Preview, UnboundedReceiver<Told>)> {
    let url = serve::url_for("");
    let nonce = bridge::new_token();
    let (page, csp) = (page(checked, place, &nonce), page_csp(&nonce));
    let (sender, told) = unbounded();
    let (loaded_sender, loaded) = oneshot::channel();
    let loaded_sender = Mutex::new(Some(loaded_sender));
    let loads = Arc::new(AtomicUsize::new(0));
    let builder = wry::WebViewBuilder::new()
        .with_custom_protocol(serve::SCHEME.into(), move |_id, request| {
            respond_to(&request, &page, &csp, &svg)
        })
        .with_ipc_handler({
            let loads = loads.clone();
            move |request: Request<String>| {
                let Some(told) = Told::parse(request.body()) else {
                    eprintln!("ignored a message from the page of an SVG");
                    return;
                };
                if matches!(told, Told::Drawn | Told::Failed) {
                    loads.fetch_add(1, Ordering::SeqCst);
                    timing::mark("svg_drawn");
                    timing::exit_if_requested();
                    let mut first = loaded_sender.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(first) = first.take() {
                        let _ = first.send(());
                    }
                }
                let _ = sender.unbounded_send(told);
            }
        })
        .with_navigation_handler({
            let url = url.clone();
            move |to| to == url || to == "about:blank"
        })
        .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny);
    let mut webview = html::make(builder, dark, window, cx)?;
    webview.load_url(&url);
    let preview = Preview {
        webview,
        url,
        loaded: Some(loaded),
        loads,
    };
    Ok((preview, told))
}

fn respond_to(
    request: &Request<Vec<u8>>,
    page: &str,
    csp: &str,
    svg: &PageBytes,
) -> Response<Cow<'static, [u8]>> {
    let (status, mime, csp, body) = match request.uri().path() {
        "/" => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            csp,
            page.as_bytes().to_vec(),
        ),
        "/picture" => (StatusCode::OK, "image/svg+xml", SVG_CSP, svg.get().to_vec()),
        _ => (StatusCode::FORBIDDEN, "text/plain", SVG_CSP, Vec::new()),
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_SECURITY_POLICY, csp)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Cow::Owned(body))
        .expect("static response parts are valid")
}

#[cfg(test)]
mod tests {
    use ne_core::picture::Refusal;

    use super::*;

    #[test]
    fn reads_what_the_page_tells_and_nothing_else() {
        assert_eq!(Told::parse("drawn"), Some(Told::Drawn));
        assert_eq!(Told::parse("failed"), Some(Told::Failed));
        let place = |chosen, corner, zoom| {
            Some(Told::Placed(Place {
                chosen,
                corner,
                zoom,
            }))
        };
        assert_eq!(
            Told::parse("place fit none none 0.5"),
            place(None, None, 0.5)
        );
        assert_eq!(
            Told::parse("place 2 -10.5 0 2"),
            place(Some(2.0), Some((-10.5, 0.0)), 2.0)
        );
        for wrong in [
            "",
            "place",
            "place x none none 1",
            "place 1 0 none 1",
            "place 1 0 0 NaN",
            "open x",
        ] {
            assert_eq!(Told::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_the_page_and_its_picture_are_given() {
        let svg = PageBytes::new(b"<svg/>".to_vec());
        let get = |path: &str| {
            let request = Request::builder()
                .uri(format!("neuedit://localhost{path}"))
                .body(Vec::new())
                .unwrap();
            let response = respond_to(&request, "<page>", "csp", &svg);
            (response.status(), response.body().to_vec())
        };
        assert_eq!(get("/"), (StatusCode::OK, b"<page>".to_vec()));
        assert_eq!(get("/picture?3"), (StatusCode::OK, b"<svg/>".to_vec()));
        for path in ["/a.svg", "/picture/", "/../picture", "/etc/passwd"] {
            assert_eq!(get(path), (StatusCode::FORBIDDEN, Vec::new()), "{path}");
        }
    }

    #[test]
    fn the_page_is_whole() {
        let fault = Fault {
            refusal: Refusal::Broken("</script>".into()),
            line: Some(12),
        };
        let told = reason(&fault);
        assert_eq!(told, "この画像は表示できません（12 行目に誤りがあります）");
        let page = page(&Err(fault), None, "abc");
        assert!(page.contains(&told) && page.contains("nonce=\"abc\""));
        for left in ["NONCE", "SCRIPT", "START"] {
            assert!(!page.contains(left), "{left}");
        }
        assert_eq!(page.matches("</script>").count(), 1);
    }
}
