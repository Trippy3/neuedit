//! What macOS expects of an app and GPUI leaves out: the menu bar's contents, being asked
//! before the app ends, and showing which clause an input method converts.

mod alert;
mod clause;
mod menu;
mod quit;

pub use alert::alert;
pub use clause::{clause, init as init_clauses};
pub use menu::{init as init_menus, tell as tell_menus, tell_newer, window_actions};
pub use quit::{init as init_quit, leave, stay};
