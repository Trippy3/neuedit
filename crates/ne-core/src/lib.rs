//! Neu Edit's core, free of GPUI so it can be tested on its own.

pub mod access;
pub mod agreed;
pub mod anchor;
pub mod bridge;
pub mod clause;
pub mod cli;
pub mod config;
pub mod disk;
pub mod document;
pub mod edition;
pub mod file_checks;
#[cfg(unix)]
pub mod file_url;
pub mod folder_tree;
#[cfg(unix)]
pub mod instance;
pub mod kind;
#[cfg(unix)]
pub mod launch;
pub mod menu;
pub mod outside;
pub mod picture;
pub mod placement;
pub mod rights;
pub mod serve;
pub mod settings;
pub mod settings_file;
pub mod shortcut;
pub mod status;
pub mod syntax;
pub mod tabs;
pub mod told;
pub mod unsaved;
pub mod untitled;
pub mod update;
