//! The shell's plugin code: the install store's commands, the native menus
//! plugins add, the file and index commands, and the developer-folder
//! watcher. `main.rs` declares this module, and every command defined here
//! is registered in `generate_handler!` in every build.

pub mod confirm;
pub mod dev_watch;
pub mod dialog_labels;
pub mod frame_guard;
pub mod package_notice;
pub mod plugin_data;
pub mod plugin_files;
pub mod plugin_index;
pub mod plugin_menus;
pub mod plugin_pdf;
// The commands themselves; the folder is named for the feature.
#[allow(clippy::module_inception)]
pub mod plugins;
