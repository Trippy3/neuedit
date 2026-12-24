//! The color behind an HTML page, for the part WebKitGTK has not painted yet.
//!
//! When a page gets wider (the folder pane closes, the window grows), GTK draws at once
//! what WebKitGTK painted for the old size, and the rest stays black until the new
//! painting comes, some 20 ms later. So that part is filled with the page's own
//! background color. The page is asked for it when it has loaded, and when the theme it
//! may follow changes.
//!
//! The page's scripts could answer something else; that would only change this color.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use javascriptcore::ValueExt as _;
use webkit2gtk::{LoadEvent, WebViewExt as _};
use wry::WebViewExtUnix as _;

/// Red, green, blue.
type Color = [u8; 3];

const WHITE: Color = [255; 3];
/// How long a page takes to follow a change of the theme.
const FOLLOWING: Duration = Duration::from_millis(300);

/// What a browser puts behind the page: the background of the root element, or else of the
/// body, or else white, which is WebKit's dark gray on a page that is dark by its scheme.
const ASK: &str = r"(() => {
  const root = document.documentElement;
  for (const element of [root, document.body]) {
    const color = element ? getComputedStyle(element).backgroundColor : '';
    if (color.startsWith('rgb(') || (color.startsWith('rgba(') && !color.endsWith(', 0)'))) return color;
  }
  const meta = document.querySelector('meta[name=color-scheme]');
  const scheme = getComputedStyle(root).colorScheme + ' ' + (meta ? meta.content : '');
  const prefersDark = matchMedia('(prefers-color-scheme: dark)').matches;
  const isDark = scheme.includes('dark') && (prefersDark || !scheme.includes('light'));
  return isDark ? 'rgb(30, 30, 30)' : 'rgb(255, 255, 255)';
})()";

/// Fill what `webview` has not painted with its page's color from now on.
pub fn fill(webview: &wry::WebView) {
    let page = webview.webview();
    let color = Rc::new(Cell::new(WHITE));
    page.connect_draw({
        let color = color.clone();
        move |_, canvas| {
            let [red, green, blue] = color.get().map(|part| f64::from(part) / 255.);
            canvas.set_source_rgb(red, green, blue);
            if let Err(error) = canvas.paint() {
                eprintln!("cannot fill the page's background: {error}");
            }
            // WebKitGTK draws the page over it.
            glib::Propagation::Proceed
        }
    });
    page.connect_load_changed({
        let color = color.clone();
        move |page, event| {
            if event == LoadEvent::Finished {
                ask(page, &color);
            }
        }
    });
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    let follows = settings.connect_gtk_application_prefer_dark_theme_notify({
        let page = page.downgrade();
        move |_| {
            let (page, color) = (page.clone(), color.clone());
            glib::timeout_add_local_once(FOLLOWING, move || {
                if let Some(page) = page.upgrade() {
                    ask(&page, &color);
                }
            });
        }
    });
    let follows = Cell::new(Some(follows));
    page.connect_destroy(move |_| {
        if let Some(follows) = follows.take() {
            settings.disconnect(follows);
        }
    });
}

fn ask(page: &webkit2gtk::WebView, color: &Rc<Cell<Color>>) {
    let color = color.clone();
    page.run_javascript(ASK, gtk::gio::Cancellable::NONE, move |answer| {
        // Without an answer (the page went away), the color it had is as good as any.
        let answer = answer.ok().and_then(|answer| answer.js_value());
        if let Some(answered) = answer.and_then(|answer| parse(&answer.to_str())) {
            color.set(answered);
        }
    });
}

/// The color in CSS's `rgb(1, 2, 3)` or `rgba(1, 2, 3, 0.5)`.
fn parse(css: &str) -> Option<Color> {
    let parts = css
        .strip_prefix("rgba(")
        .or_else(|| css.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let mut parts = parts.split(',').map(|part| part.trim().parse::<u8>().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_the_color_the_page_answers() {
        assert_eq!(parse("rgb(255, 238, 221)"), Some([255, 238, 221]));
        assert_eq!(parse("rgba(1, 2, 3, 0.5)"), Some([1, 2, 3]));
        assert_eq!(parse("rgb(1, 2)"), None);
        assert_eq!(parse("rgb(256, 0, 0)"), None);
        assert_eq!(parse("color(display-p3 1 0 0)"), None);
        assert_eq!(parse(""), None);
    }
}
