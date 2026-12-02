//! The kernel's own test kit, compiled in place so the gate writes files
//! with the very code the kernel's specs use (no copy to drift).
#[path = "../../../kernel/tests/common/format_scan.rs"]
pub mod format_scan;
#[path = "../../../kernel/tests/common/future_file.rs"]
pub mod future_file;
