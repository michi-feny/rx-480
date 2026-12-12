//! `VICTORY_NULL_SLOT_LOG=1` (off by default): why the host could not make a
//! view, and what its slot holds afterwards.
//!
//! The message this probe explains is `descriptor/host.rs`, "placed unordered
//! texture view not mirrored (null: writes through it are lost)": the title
//! placed a texture in its own memory and asked for a view of it, the host has
//! no copy of that texture, so it makes no view and the slot gets a null one.
//!
//! `HostHeap::copy_nulls` is **not** part of that chain, and cannot be: it
//! copies the heap's null block over a range of *slots* ([`crate::descriptor`]:
//! `fill_null`, `release`, `release_many` â€” refilling slots that are given
//! back), it never makes or mirrors a texture. A slot whose view the host
//! refuses is filled by `null_for`, not by `copy_nulls`. So "a mirror exists
//! (`copy_nulls`) and yet `not mirrored` is logged" is no contradiction: the
//! two say different things about different objects â€” a descriptor about a
//! slot, the message about a resource.
//!
//! ```text
//! null_slot: kind=<srv|uav|cbv> slot=<n> reason=<...> has_null=<yes|no> copy_null_used=<yes|no>
//! null_slot: not_mirrored=<n> with_null=<n> copied=<n>
//! ```
//!
//! * `kind` â€” the view the title asked for: `uav` (unordered access), `srv`
//!   (shader resource) or `cbv` (constant buffer). The warning's own text says
//!   "unordered" even for the shader-resource case; `kind` is what it was.
//! * `slot` â€” the host descriptor slot (`descriptor/host.rs`, `HostHeap`).
//! * `reason` â€” why no view was made: `title_not_writable` (the title's
//!   description of the placed texture has no `ALLOW_UNORDERED_ACCESS`, so the
//!   host may build no unordered view of any copy of it), `no_writable_texture`
//!   (the description allows it, but no texture of ours is at the placed
//!   address), `no_host_texture` (a shader view of a placed texture with no
//!   host texture at its address).
//! * `has_null` â€” the slot got a null view, so a shader reads zeros instead of
//!   a wild address (`yes`), or the call left the slot as it was (`no`).
//! * `copy_null_used` â€” that null was copied from a cached null descriptor
//!   (`copy_cached_null`, `create_null_raw_uav_raw`) instead of being made.
//!   This is the "cheap null" side of the question, and it is what
//!   `copy_nulls` feeds as well; it says nothing about the lost writes.
//!
//! A case that N25 (`crate::n25_null`, `VICTORY_NULL_COPY=1`) rescues never
//! reaches this probe: the slot gets a real texture instead of a null one.
//! Purely an observation: nothing here makes, keeps or changes a descriptor.
//!
//! At most [`LINES_PER_WINDOW`] lines per [`WINDOW_MS`]; the counters line
//! follows in the window that dropped lines, so the numbers lose nothing.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// `VICTORY_NULL_SLOT_LOG=1|on|true|yes` (default off).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("VICTORY_NULL_SLOT_LOG").is_ok_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        });
        if on {
            eprintln!(
                "null_slot: log on, {LINES_PER_WINDOW} lines per {} ms, one per view the host cannot make",
                WINDOW_MS
            );
        }
        on
    })
}

/// The kind of view the title asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Cbv,
    Srv,
    Uav,
}

impl Kind {
    /// The kind of `view`.
    pub(crate) fn of(view: &crate::descriptor::View) -> Kind {
        use crate::descriptor::View;
        match view {
            View::Constant(..) => Kind::Cbv,
            View::Unordered(..) | View::Placed(true, ..) => Kind::Uav,
            _ => Kind::Srv,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Cbv => "cbv",
            Kind::Srv => "srv",
            Kind::Uav => "uav",
        }
    }
}

/// Why the host made no view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    /// The title's description of the placed texture allows no unordered
    /// access (`flags & 4` unset): no unordered view of any copy of it.
    TitleNotWritable,
    /// The description allows it, but no texture of ours is at the address.
    NoWritableTexture,
    /// A shader (not unordered) view of a placed texture with no host texture
    /// at its address.
    NoHostTexture,
}

/// Why the host makes no view of the memory the title placed a texture at,
/// from the title description's words (`resource`, word 12 bit 2:
/// `ALLOW_UNORDERED_ACCESS`).
pub(crate) fn why_of(unordered: bool, resource: &[u32; 14]) -> Why {
    if !unordered {
        Why::NoHostTexture
    } else if resource[12] & 4 == 0 {
        Why::TitleNotWritable
    } else {
        Why::NoWritableTexture
    }
}

impl Why {
    fn word(self) -> &'static str {
        match self {
            Why::TitleNotWritable => "title_not_writable",
            Why::NoWritableTexture => "no_writable_texture",
            Why::NoHostTexture => "no_host_texture",
        }
    }
}

thread_local! {
    /// The miss of this thread that has not landed in a slot yet: the slot the
    /// view was being made for (`None`: the caller did not say) and its reason.
    static PENDING: Cell<Option<(Option<u32>, Why)>> = const { Cell::new(None) };
    /// A null descriptor was copied from a cached one since the miss.
    static COPIED: Cell<bool> = const { Cell::new(false) };
}

/// Since the start: every view the host could not make, how many of their
/// slots got a null view, and how many of those nulls were copied.
static NOT_MIRRORED: AtomicU64 = AtomicU64::new(0);
static WITH_NULL: AtomicU64 = AtomicU64::new(0);
static COPIED_NULL: AtomicU64 = AtomicU64::new(0);

/// The host could not make `why` for the slot `slot` (a view it was being made
/// for: `None` where the caller does not know the slot). Called by `make` just
/// before it gives up; the line comes from [`landed`], where the slot's fate is
/// known.
pub(crate) fn miss(slot: Option<u32>, why: Why) {
    if !on() {
        return;
    }
    NOT_MIRRORED.fetch_add(1, Relaxed);
    PENDING.with(|p| p.set(Some((slot, why))));
}

/// A null descriptor was written from a cached one (`copy_cached_null`).
pub(crate) fn copied() {
    if on() {
        COPIED.with(|c| c.set(true));
    }
}

/// Slot `slot` has been written after a [`miss`]: a null view (`has_null`), or
/// nothing at all. Says the line if the miss was for this slot.
///
/// The miss is taken either way (one case, one chance): a caller that did not
/// name its slot, or another slot of another heap, gets no line â€” a slot
/// number means nothing outside its own heap â€” and the case shows up in the
/// counters alone.
pub(crate) fn landed(slot: u32, kind: Kind, has_null: bool) {
    if !on() {
        return;
    }
    let Some((for_slot, why)) = PENDING.with(|p| p.take()) else {
        return;
    };
    if for_slot != Some(slot) {
        return;
    }
    let copied = COPIED.with(|c| c.replace(false));
    if has_null {
        WITH_NULL.fetch_add(1, Relaxed);
    }
    if copied && has_null {
        COPIED_NULL.fetch_add(1, Relaxed);
    }
    say(line(kind, slot, why, has_null, copied && has_null));
}

/// The line of one case.
fn line(kind: Kind, slot: u32, why: Why, has_null: bool, copy_null_used: bool) -> String {
    format!(
        "null_slot: kind={} slot={slot} reason={} has_null={} copy_null_used={}",
        kind.word(),
        why.word(),
        if has_null { "yes" } else { "no" },
        if copy_null_used { "yes" } else { "no" },
    )
}

/// The counters, as [`say`] writes them each window.
fn counters() -> String {
    format!(
        "null_slot: not_mirrored={} with_null={} copied={}",
        NOT_MIRRORED.load(Relaxed),
        WITH_NULL.load(Relaxed),
        COPIED_NULL.load(Relaxed)
    )
}

const LINES_PER_WINDOW: u32 = 12;
const WINDOW_MS: u64 = 10_000;

/// Writes `text` within the line budget; a window that dropped lines closes
/// with the counters.
fn say(text: String) {
    /// Start of this window (ms since the start), lines written, lines dropped.
    static WINDOW: Mutex<(u64, u32, bool)> = Mutex::new((0, 0, false));
    let now = {
        static BEGAN: OnceLock<std::time::Instant> = OnceLock::new();
        BEGAN.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
    };
    let mut window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if now.saturating_sub(window.0) >= WINDOW_MS {
        let dropped = std::mem::replace(&mut window.2, false);
        *window = (now, 0, false);
        if dropped {
            let counters = counters();
            drop(window);
            eprintln!("{counters}");
            window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        }
    }
    if window.1 >= LINES_PER_WINDOW {
        window.2 = true;
        return;
    }
    window.1 += 1;
    drop(window);
    eprintln!("{text}");
}

#[cfg(test)]
mod tests {
    use super::{Kind, Why, line, why_of};

    /// The three ways the host has no view of a placed texture, from the
    /// title's own words.
    #[test]
    fn a_placed_texture_says_why_it_has_no_view() {
        let mut resource = [0u32; 14];
        // A 2D texture of ours that allows unordered access.
        resource[0] = 3;
        resource[12] = 4;
        assert_eq!(why_of(true, &resource), Why::NoWritableTexture);
        resource[12] = 0;
        assert_eq!(why_of(true, &resource), Why::TitleNotWritable);
        assert_eq!(why_of(false, &resource), Why::NoHostTexture);
    }

    /// The line has the shape the order and the later runs grep for.
    #[test]
    fn a_case_is_one_line_in_the_agreed_shape() {
        assert_eq!(
            line(Kind::Uav, 4100, Why::TitleNotWritable, true, true),
            "null_slot: kind=uav slot=4100 reason=title_not_writable has_null=yes copy_null_used=yes"
        );
        assert_eq!(
            line(Kind::Srv, 7, Why::NoHostTexture, false, false),
            "null_slot: kind=srv slot=7 reason=no_host_texture has_null=no copy_null_used=no"
        );
        assert_eq!(
            line(Kind::Cbv, 1, Why::NoWritableTexture, true, false),
            "null_slot: kind=cbv slot=1 reason=no_writable_texture has_null=yes copy_null_used=no"
        );
    }

    /// Off by default: no switch, no line, and nothing counted.
    #[test]
    fn the_log_is_off_by_default() {
        if std::env::var("VICTORY_NULL_SLOT_LOG").is_ok() {
            eprintln!("skipping: VICTORY_NULL_SLOT_LOG is set in this shell");
            return;
        }
        assert!(!super::on());
        super::miss(Some(3), Why::TitleNotWritable);
        super::copied();
        super::landed(3, Kind::Uav, true);
        assert_eq!(super::counters(), "null_slot: not_mirrored=0 with_null=0 copied=0");
    }
}
