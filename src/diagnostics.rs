//! Opt-in diagnostic messages, turned on with `life --verbose ...`.
//!
//! They go to stderr, prefixed with `[life]`, so normal output stays clean
//! and scripts reading stdout are unaffected. A plain flag and `eprintln!`
//! cover a single-process CLI; no logging crate is needed.
//!
//! Only log paths, versions, counts and step names. Never log task titles,
//! note text, habit names or anything else the user wrote.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Prints the message when diagnostics are on. Taking a closure means the
/// text is not even built otherwise.
pub fn log(message: impl FnOnce() -> String) {
    if ENABLED.load(Ordering::Relaxed) {
        eprintln!("[life] {}", message());
    }
}
