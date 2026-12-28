//! HTML preview in an embedded WebView, served through the private scheme.
//!
//! What may be served is decided by `ne_core::serve`; links leave the page only
//! through `ne_core::bridge`. Navigation away from the scheme and new windows
//! are refused.
//!
//! The page's own file is served from [`PageBytes`], the bytes the document last took
//! from disk or saved, not read again: reloading then never shows a change the document
//! refused (made under unsaved edits, or not readable as text). The page is known by
//! the URL it was loaded from, not by the file that URL now leads to, so this holds
//! when the file is deleted or replaced by a link. The files it loads (styles, scripts,
//! images) come from disk.

use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::channel::mpsc::UnboundedSender;
use futures::channel::oneshot;
use gpui_kit::{App, Window};
use gpui_webview::WebView;
use ne_core::shortcut::Shortcut;
use ne_core::{bridge, disk, serve, told};
use wry::http::{Request, Response, StatusCode, header};

use crate::{linux, timing};

/// The page is the document, opened as HTML: its file's own name (a link named `.html`
/// may lead to any file) does not decide its type.
const PAGE_MIME: &str = "text/html; charset=utf-8";

/// The bytes of the page's own file as the document holds them, shared with the
/// WebView's scheme handler.
#[derive(Clone)]
pub struct PageBytes(Arc<Mutex<Arc<[u8]>>>);

impl PageBytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Arc::new(Mutex::new(bytes.into())))
    }

    /// The document took (or saved) these bytes: serve them from now on.
    pub fn set(&self, bytes: Vec<u8>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = bytes.into();
    }

    /// What is served now.
    pub fn get(&self) -> Arc<[u8]> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A WebView showing an HTML file, and the URL it loaded it from.
pub struct Preview {
    pub webview: WebView,
    pub url: String,
    /// Resolves when the page has first finished loading, for whoever takes it.
    pub loaded: Option<oneshot::Receiver<()>>,
    /// How many times the page has finished loading (reloads too).
    pub loads: Arc<AtomicUsize>,
}

/// Where a page is scrolled to: `scrollX` and `scrollY`, in CSS pixels.
pub type PageScroll = (f64, f64);

/// Ask the page where it is scrolled to. Resolves to `None` if the page does not say.
pub fn page_scroll(webview: &WebView) -> oneshot::Receiver<Option<PageScroll>> {
    let (sender, receiver) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let asked = webview.raw().evaluate_script_with_callback(
        "[window.scrollX, window.scrollY]",
        move |json| {
            let sender = sender.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(sender) = sender {
                let _ = sender.send(parse_scroll(&json));
            }
        },
    );
    if let Err(error) = asked {
        eprintln!("cannot ask the page where it is scrolled to: {error}");
    }
    receiver
}

/// The scroll position in the JSON the page answered with: `[x, y]`.
fn parse_scroll(json: &str) -> Option<PageScroll> {
    let inner = json.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut numbers = inner.split(',').map(|number| number.trim().parse::<f64>());
    match (numbers.next(), numbers.next(), numbers.next()) {
        (Some(Ok(x)), Some(Ok(y)), None) if x.is_finite() && y.is_finite() => Some((x, y)),
        _ => None,
    }
}

/// Show the HTML file `file`, whose own bytes are served from `page`. `file` is the
/// file those bytes were read from, as `disk::leads_to` names it (canonical): it is not
/// looked up again, as a link may have moved on since, or the file gone.
pub fn build(
    file: &Path,
    page: PageBytes,
    dark: bool,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<Preview> {
    fail_for_tests()?;
    anyhow::ensure!(file.is_absolute(), "{} is not absolute", file.display());
    let file = file.to_path_buf();
    // Served from memory under its name, the page skips `serve::resolve`'s type check.
    anyhow::ensure!(
        serve::may_be_page(&file),
        "{} is not an HTML file",
        file.display()
    );
    let root = file
        .parent()
        .ok_or_else(|| anyhow::anyhow!("HTML file has no parent folder"))?
        .to_path_buf();
    let name = file
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("HTML file has no name"))?
        .to_string_lossy()
        .into_owned();
    let token = bridge::new_token();
    let script = bridge::script(&token);
    let (loaded_sender, loaded) = oneshot::channel();
    let loads = Arc::new(AtomicUsize::new(0));

    let builder = wry::WebViewBuilder::new()
        .with_custom_protocol(serve::SCHEME.into(), {
            let name = name.clone();
            move |_id, request| respond_to(&root, &name, &page, &request)
        })
        .with_initialization_script(&script)
        .with_initialization_script(crate::page_spot::INPUT_WATCH)
        .with_ipc_handler(move |request: Request<String>| {
            match bridge::parse_open(request.body(), &token) {
                Some(url) => open_externally(url),
                None => eprintln!("ignored an IPC message without the page token"),
            }
        })
        .with_navigation_handler(|url| url.starts_with("neuedit:") || url == "about:blank")
        .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny)
        .with_on_page_load_handler({
            let loaded = Mutex::new(Some(loaded_sender));
            let loads = loads.clone();
            move |event, _url| {
                if matches!(event, wry::PageLoadEvent::Finished) {
                    loads.fetch_add(1, Ordering::SeqCst);
                    timing::mark("html_loaded");
                    timing::exit_if_requested();
                    let first = loaded.lock().unwrap_or_else(PoisonError::into_inner).take();
                    if let Some(first) = first {
                        let _ = first.send(());
                    }
                }
            }
        });
    let mut webview = make(builder, dark, window, cx)?;
    let url = serve::url_for(&name);
    webview.load_url(&url);
    Ok(Preview {
        webview,
        url,
        loaded: Some(loaded),
        loads,
    })
}

/// Make the WebView of `builder`. Its page is to be loaded only after this: fonts must be set
/// before the first load.
pub fn make(
    builder: wry::WebViewBuilder,
    dark: bool,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<WebView> {
    let webview = WebView::build(builder, window, cx)?;
    #[cfg(target_os = "linux")]
    crate::page_canvas::fill(webview.raw());
    set_default_fonts(&webview);
    linux::silence_gtk();
    set_color_scheme(dark);
    Ok(webview)
}

/// For `tools/smoke.py`: with `NE_TEST_FAIL_WEBVIEW_AFTER=<n>`, every page after the
/// first `n` fails to be made, as a WebView that cannot be made would.
fn fail_for_tests() -> anyhow::Result<()> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let Some(limit) = std::env::var("NE_TEST_FAIL_WEBVIEW_AFTER")
        .ok()
        .and_then(|limit| limit.parse::<usize>().ok())
    else {
        return Ok(());
    };
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    anyhow::ensure!(made < limit, "NE_TEST_FAIL_WEBVIEW_AFTER={limit}");
    Ok(())
}

/// While the page has the keyboard focus, WebKitGTK gets every key, so GPUI never sees
/// Neu Edit's shortcuts. Catch them on the page and send them to `shortcuts`; every other
/// key, Ctrl+C included, stays with the page. So does F10 while an input method composes in
/// the page: Mozc makes half-width letters with it. (macOS: the menu bar's key equivalents
/// reach the app whatever has the focus.)
#[cfg(target_os = "linux")]
pub fn catch_shortcuts(webview: &WebView, shortcuts: UnboundedSender<Shortcut>) {
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk::gdk::ModifierType;
    use gtk::glib::Propagation;
    use gtk::prelude::*;
    use webkit2gtk::{InputMethodContextExt as _, WebViewExt as _};
    use wry::WebViewExtUnix as _;

    let page = webview.raw().webview();
    let composing = Rc::new(Cell::new(false));
    if let Some(input) = page.input_method_context() {
        let (started, finished) = (composing.clone(), composing.clone());
        input.connect_preedit_started(move |_| started.set(true));
        input.connect_preedit_finished(move |_| finished.set(false));
    }
    let page: gtk::Widget = page.upcast();
    page.connect_key_press_event(move |_, key| {
        let state = key.state();
        let name = key.keyval().name();
        let shortcut = name
            .as_deref()
            .and_then(ne_core::shortcut::Key::from_gtk_name)
            .and_then(|key| {
                ne_core::shortcut::lookup(
                    key,
                    state.contains(ModifierType::CONTROL_MASK),
                    state.contains(ModifierType::SHIFT_MASK),
                    state.intersects(ModifierType::MOD1_MASK | ModifierType::SUPER_MASK),
                )
            });
        match shortcut {
            Some(Shortcut::Menu) if composing.get() => Propagation::Proceed,
            Some(shortcut) if shortcuts.unbounded_send(shortcut).is_ok() => Propagation::Stop,
            _ => Propagation::Proceed,
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn catch_shortcuts(_: &WebView, _: UnboundedSender<Shortcut>) {}

/// The largest file a page gets. All of it is held in memory, by the page once more.
const MOST_SERVED_BYTES: u64 = 256 * 1024 * 1024;

/// Answer a request from the page. The page itself (`page_name`, the name it was loaded
/// as) comes from `page`; any other file is served only if `serve` allows it.
fn respond_to(
    root: &Path,
    page_name: &str,
    page: &PageBytes,
    request: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let request_path = request.uri().path();
    let served = if serve::is_page(request_path, page_name) {
        Ok((PAGE_MIME, page.get().to_vec()))
    } else {
        serve::resolve(root, request_path)
            .map_err(|refusal| (StatusCode::FORBIDDEN, format!("{refusal:?}")))
            .and_then(|path| {
                let mime = serve::mime(&path).unwrap_or("application/octet-stream");
                // On the window's own thread: it must not wait for a pipe.
                disk::read_at_most(&path, MOST_SERVED_BYTES)
                    .map(|bytes| (mime, bytes))
                    .map_err(|error| (StatusCode::NOT_FOUND, error.to_string()))
            })
    };
    let (status, mime, body) = match served {
        Ok((mime, bytes)) => (StatusCode::OK, mime, bytes),
        Err((status, reason)) => {
            let refused = format!("refused {}: {reason}", request.uri());
            eprintln!("{}", told::line(&refused));
            (status, "text/plain", Vec::new())
        }
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_SECURITY_POLICY, serve::CSP)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Cow::Owned(body))
        .expect("static response parts are valid")
}

fn open_externally(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    if let Err(error) = std::process::Command::new(opener).arg(url).spawn() {
        let failed = format!("failed to open {url}: {error}");
        eprintln!("{}", told::line(&failed));
    }
}

/// Page-independent default fonts, like a browser's font preferences. Pages that name
/// their own fonts keep them. Without a CJK default, WebKitGTK falls back glyph by glyph
/// for Japanese text, which doubled the load time of a real 5,000-character report.
#[cfg(target_os = "linux")]
fn set_default_fonts(webview: &WebView) {
    use webkit2gtk::{SettingsExt as _, WebViewExt as _};
    use wry::WebViewExtUnix as _;

    // `system-ui` resolves to GTK's font, which on Ubuntu has no Japanese glyphs.
    // This changes GTK's settings for this process only.
    if let Some(gtk_settings) = gtk::Settings::default() {
        use gtk::prelude::GtkSettingsExt as _;
        gtk_settings.set_gtk_font_name(Some("Noto Sans CJK JP 11"));
    }
    let Some(settings) = webview.raw().webview().settings() else {
        return;
    };
    settings.set_default_font_family("Noto Sans CJK JP");
    settings.set_sans_serif_font_family("Noto Sans CJK JP");
    settings.set_serif_font_family("Noto Serif CJK JP");
    settings.set_monospace_font_family("Noto Sans Mono CJK JP");
}

/// WKWebView already cascades to Hiragino for Japanese.
#[cfg(not(target_os = "linux"))]
fn set_default_fonts(_: &WebView) {}

/// Tell WebKit the app's theme so pages with `prefers-color-scheme` follow it. WebKitGTK
/// derives the preference from GTK's settings; this changes them for this process only.
/// Before the first preview GTK is not running (and must not be asked: it panics); the
/// first preview is then told the theme when it is built.
#[cfg(target_os = "linux")]
pub fn set_color_scheme(dark: bool) {
    use gtk::prelude::GtkSettingsExt as _;
    if !gtk::is_initialized_main_thread() {
        return;
    }
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
}

/// WKWebView follows the window's appearance.
#[cfg(not(target_os = "linux"))]
pub fn set_color_scheme(_: bool) {}

#[cfg(test)]
mod tests {
    use super::parse_scroll;

    #[test]
    fn reads_the_scroll_position_the_page_answers() {
        assert_eq!(parse_scroll("[0,120]"), Some((0.0, 120.0)));
        assert_eq!(parse_scroll(" [12.5, 3] "), Some((12.5, 3.0)));
        assert_eq!(parse_scroll("\"[0,120]\""), None);
        assert_eq!(parse_scroll("[0]"), None);
        assert_eq!(parse_scroll("[0,1,2]"), None);
        assert_eq!(parse_scroll("null"), None);
    }
}
