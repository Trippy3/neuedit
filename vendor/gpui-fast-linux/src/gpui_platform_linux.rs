// Modified by Longbridge for gpui-fast.
// Modified for Neu Edit: see vendor/README.md.
#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod fast;
mod linux;

#[cfg(feature = "x11")]
pub use fast::input_order::{after_input, leave_composition};
pub use linux::{current_platform, linux_platform};
