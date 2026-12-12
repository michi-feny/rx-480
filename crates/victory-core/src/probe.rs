//! The GPU Loc Sig probe's first call, seen from the title's code.
//!
//! `crates/victory-loader/src/probe_hook.rs` redirects the probe's poll
//! through a stub of ours; the stub writes 1 into [`FLAG`] the first time it
//! runs. The GPU layer's list trace (`crates/victory-gpu/src/list.rs`) starts
//! on that flag, so the calls the title makes after its probe are logged in
//! both a run that loads and a run that stalls and can be compared.

use std::sync::atomic::{AtomicU64, Ordering};

/// 0 until the probe has run once, then 1. The stub writes it; read by
/// [`taken`].
pub static FLAG: AtomicU64 = AtomicU64::new(0);

/// How often the probe ran; the stub increments it.
pub static HITS: AtomicU64 = AtomicU64::new(0);

/// Whether the probe has run.
pub fn hits() -> u64 {
    HITS.load(Ordering::Relaxed)
}

/// Whether the probe has run.
pub fn taken() -> bool {
    FLAG.load(Ordering::Relaxed) != 0
}
