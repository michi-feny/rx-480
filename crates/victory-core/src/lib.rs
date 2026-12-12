//! Shared plumbing for every VIctory crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.

pub mod config;
/// What to print when the guest crashes: the parts that have something to say
/// (a ring buffer of the last fallback actions, `victory-gpu`) register here,
/// so the crash reporter (`victory-loader`) reaches them without depending on
/// them.
pub mod crash_hook;
/// The GPU Loc Sig probe's first call, seen from the title's code.
pub mod nullwatch;
pub mod probe;
pub mod logging;
pub mod pad;
pub mod policy;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};
