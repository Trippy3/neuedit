//! What macOS expects of an app and GPUI leaves out: the menu bar's contents, and being
//! asked before the app ends.

mod alert;
mod menu;
mod quit;

pub use alert::alert;
pub use menu::{init as init_menus, window_actions};
pub use quit::{init as init_quit, leave, stay};
