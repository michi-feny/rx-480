//! N19: how many draws need the barycentrics stand-in, how many of them found
//! a pipeline, and how many fell out — one line per frame, default **OFF**
//! (`VICTORY_BARY_COUNT=1`, also `on`/`true`/`yes`).
//!
//! The card has no `SV_Barycentrics` (`barycentrics_supported=false`) and the
//! title needs it for skin and detail work. This counts the need, it does not
//! emulate it:
//!
//! ```text
//! hier bin ich: BARY f=812 bedarf=41 pipeline=41 ausfall=0
//! ```
//!
//! * `bedarf` — draws (and mesh dispatches) of a title pipeline whose pixel
//!   stage names `SV_Barycentrics` (`crate::pipeline::bary_needs`, asked once
//!   per pipeline);
//! * `pipeline` — of those, the ones a host pipeline recorded;
//! * `ausfall` — the rest: no host pipeline, or the draw path dropped it.
//!
//! Read the three numbers together: `ausfall` is what a pipeline fix can move,
//! and it is zero when every need is served. A run with the counter on costs
//! one cached lookup per draw.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::This;

/// Whether the counter runs. One `OnceLock` load on the draw path, no
/// allocation and no lock while it is off.
#[inline(always)]
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::flag_on("VICTORY_BARY_COUNT"))
}

static FRAME_NEED: AtomicU64 = AtomicU64::new(0);
static FRAME_WITH: AtomicU64 = AtomicU64::new(0);
static FRAME_OUT: AtomicU64 = AtomicU64::new(0);

/// What each title pipeline was found to need, asked once: a container scan
/// per draw would cost more than the count is worth.
static NEED: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);

/// Whether this title pipeline's pixel stage names `SV_Barycentrics`.
fn needs(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    let key = this as usize;
    if let Some(needs) = NEED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|map| map.get(&key).copied())
    {
        return needs;
    }
    // A pipeline whose container is not readable yet is asked again.
    let Some(needs) = crate::pipeline::bary_needs(this) else {
        return false;
    };
    NEED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, needs);
    needs
}

/// A draw or mesh dispatch of `this` was recorded.
pub(crate) fn drawn(this: This) {
    if !on() || !needs(this) {
        return;
    }
    FRAME_NEED.fetch_add(1, Ordering::Relaxed);
    FRAME_WITH.fetch_add(1, Ordering::Relaxed);
}

/// A draw or mesh dispatch of `this` was left out.
pub(crate) fn dropped(this: This) {
    if !on() || !needs(this) {
        return;
    }
    FRAME_NEED.fetch_add(1, Ordering::Relaxed);
    FRAME_OUT.fetch_add(1, Ordering::Relaxed);
}

/// The line of one frame's numbers.
fn line(frame: u64, need: u64, with: u64, out: u64) -> String {
    format!("hier bin ich: BARY f={frame} bedarf={need} pipeline={with} ausfall={out}")
}

/// Once a frame: the line, then the counts start again. A frame that needed
/// nothing stays silent.
pub(crate) fn tick() {
    if !on() {
        return;
    }
    let need = FRAME_NEED.swap(0, Ordering::Relaxed);
    let with = FRAME_WITH.swap(0, Ordering::Relaxed);
    let out = FRAME_OUT.swap(0, Ordering::Relaxed);
    // Auftrag H (line 30): the same numbers, summed over 10 s for the plan's
    // `bary: need=â€¦ fallback=â€¦ refused=â€¦` line. Not counted twice.
    crate::meas::bary::note(need, with, out);
    if need == 0 && with == 0 && out == 0 {
        return;
    }
    eprintln!("{}", line(crate::frame::current(), need, with, out));
}

#[cfg(test)]
mod tests {
    use super::line;

    /// The line is the one an acceptance run greps for.
    #[test]
    fn the_line_names_the_three_numbers() {
        assert_eq!(
            line(812, 41, 41, 0),
            "hier bin ich: BARY f=812 bedarf=41 pipeline=41 ausfall=0"
        );
    }
}
