//! Hooks that run when the guest crashes or is about to end the process.
//!
//! The crash reporter lives in `victory-loader`, the state worth printing (the
//! last fallback actions) in `victory-gpu`; neither depends on the other, so
//! the state registers here and the reporter calls it. Each hook prints its own
//! last lines; nothing is kept when it was never registered.

use std::sync::{Mutex, OnceLock};

type Hook = fn(&str);

fn hooks() -> &'static Mutex<Vec<Hook>> {
    static HOOKS: OnceLock<Mutex<Vec<Hook>>> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Registers a hook. `why` is what happened ("first-chance exception", or the
/// kind of abort), so a hook can decide what to print.
pub fn add(hook: Hook) {
    let mut hooks = hooks().lock().unwrap_or_else(|e| e.into_inner());
    if !hooks.contains(&hook) {
        hooks.push(hook);
    }
}

/// Runs every registered hook. Called from the crash reporter, before it
/// prints its own lines, so the state is printed even when the process ends
/// right after.
pub fn fire(why: &str) {
    let hooks = hooks().lock().unwrap_or_else(|e| e.into_inner()).clone();
    for hook in hooks {
        hook(why);
    }
}
