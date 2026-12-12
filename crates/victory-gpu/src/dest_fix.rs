//! `VICTORY_COPY_DEST_FIX=1` (Vorgabe **AUS**): the destination's state is put
//! back when the copy is then **refused**.
//!
//! The path of a copy first sets the states of both sides (the source to
//! `COPY_SOURCE`, the destination to `COPY_DEST`) and only then hands the copy
//! to the stricter gate of [`crate::kopiepruefung`]. If that gate refuses it,
//! the destination stands in the state of a copy that never happened: the next
//! pass reads that state as a fact.
//!
//! With the switch on, [`before`] keeps the state the destination had **before**
//! and [`refused`] puts it back before the pass goes on. With the switch off the
//! path is line for line what it is today ([`before`] then only calls
//! [`crate::list::ensure_state`] and returns nothing).
//!
//! Lines (one per correction, the first 40, then every 4096th):
//!
//! ```text
//! hier bin ich: DESTFIX ziel=0x<hex> vorher=0x<hex> nachher=0x<hex> n=<n>
//! ```
//!
//! `vorher` is the state the copy put the destination in (`0x400` =
//! `COPY_DEST`), `nachher` the one it had before, `n` the running count of
//! corrections. A state that our lists do not manage (a copy whose states are
//! set with explicit barriers, e.g. the twin copies and the buffer copies) has
//! nothing to put back; [`before`] then yields `None`, and [`refused`] does
//! nothing.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `VICTORY_COPY_DEST_FIX=1` (Vorgabe aus).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_COPY_DEST_FIX");
        if on {
            eprintln!(
                "hier bin ich: DESTFIX an=1 (der Ziel-Zustand einer abgelehnten Kopie wird zurueckgelegt, erste 40 Zeilen, danach jede 4096.)"
            );
        }
        on
    })
}

/// Says at the start whether the switch is on (nothing when it is off).
pub(crate) fn announce() {
    let _ = on();
}

/// The state a copy gives its destination (`D3D12_RESOURCE_STATE_COPY_DEST`).
const COPY_DEST: u32 = 0x400;

/// Corrections since the start.
static FIXED: AtomicU64 = AtomicU64::new(0);
/// Lines written (the first [`MOST`], then every [`STEP`]th).
static SAID: AtomicU64 = AtomicU64::new(0);
const MOST: u64 = 40;
const STEP: u64 = 4096;

/// Sets the copy destination `resource` to `wanted` and yields the state it had
/// before (`None`: the switch is off, or this was its first use in this list —
/// then there is nothing to put back).
pub(crate) fn before(
    list: &crate::host::HostList,
    resource: crate::object::This,
    wanted: u32,
) -> Option<u32> {
    if !on() {
        crate::list::ensure_state(list, resource, wanted);
        return None;
    }
    crate::list::ensure_state_before(list, resource, wanted)
}

/// The copy onto `resource` was refused after its destination had been set to
/// `COPY_DEST`: the destination gets `was` back.
pub(crate) fn refused(
    list: &crate::host::HostList,
    resource: crate::object::This,
    was: Option<u32>,
    _wo: &'static str,
) {
    let Some(was) = was else {
        return;
    };
    if was != COPY_DEST {
        crate::list::ensure_state(list, resource, was);
        undo_counted(resource as usize, was);
    }
}

/// Count one correction and — the first [`MOST`], then every [`STEP`]th — write
/// its line.
fn undo_counted(resource: usize, was: u32) {
    let n = FIXED.fetch_add(1, Relaxed) + 1;
    let said = SAID.fetch_add(1, Relaxed);
    if said >= MOST && !n.is_multiple_of(STEP) {
        return;
    }
    eprintln!("hier bin ich: DESTFIX ziel=0x{resource:x} vorher=0x{COPY_DEST:x} nachher=0x{was:x} n={n}");
}

#[cfg(test)]
mod tests {
    use super::on;

    /// Off by default: nothing is counted and nothing is said.
    #[test]
    fn dest_fix_is_off_by_default() {
        if std::env::var("VICTORY_COPY_DEST_FIX").is_ok() {
            eprintln!("skipping: VICTORY_COPY_DEST_FIX is set in this shell");
            return;
        }
        assert!(!on());
        assert_eq!(super::FIXED.load(std::sync::atomic::Ordering::Relaxed), 0);
    }
}
