//! `VICTORY_LAST_OPS` (F153bu, e171: **on by default**; `=0` turns it off): the
//! last operations of every list are
//! kept in memory and written when the host device is removed — so the report
//! of a dead GPU ends with what was recorded just before it stood still.
//!
//! A hang report otherwise holds the lists' counts and the removal reason, not
//! the order the last operations were recorded in: "the GPU stood still" plus
//! "which draw or dispatch came last" is the question, and the driver's answer
//! (a pipeline state that could not be deserialised, for one) points at a
//! program only if the ring says the program was in the submission.
//!
//! Observation only: one entry per draw, dispatch or indirect call while the
//! switch is on, in a ring of the last [`PER_LIST`] per list. Nothing is drawn
//! differently and no cache key moves.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Operations kept per list.
pub(crate) const PER_LIST: usize = 64;
/// Lists kept (the busiest last; an older one falls out).
pub(crate) const LISTS: usize = 8;

/// One recorded operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Op {
    /// `draw`, `draw_indexed`, `dispatch`, `mesh`, `indirekt`.
    pub(crate) kind: &'static str,
    /// The program label (`vertex+pixel`, or a compute program's hash).
    pub(crate) program: String,
    /// Three numbers of the call: vertices/instances/first, or x/y/z.
    pub(crate) numbers: [u32; 3],
    /// The first target as `f<format> <w>x<h>`, when there is one.
    pub(crate) target: String,
}

/// The lists' rings, the list touched last first.
static RINGS: Mutex<Vec<(usize, VecDeque<Op>)>> = Mutex::new(Vec::new());
/// Said once, so a removal report holds the ring once.
static DUMPED: AtomicBool = AtomicBool::new(false);

/// `VICTORY_LAST_OPS` (N9: default **off**; set any truthy value to keep the
/// rings).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_LAST_OPS");
        if on {
            eprintln!(
                "hier bin ich: LETZTE VICTORY_LAST_OPS={} je-liste={PER_LIST} listen={LISTS}",
                u8::from(on)
            );
        }
        on
    })
}

/// Whether the ring is kept: by its own switch (the slow-list detector is not
/// part of this fork yet, so there is no second reason).
pub(crate) fn keeping() -> bool {
    on()
}

/// Records one operation for the list `list`.
pub(crate) fn note(list: usize, op: Op) {
    // F153l: a list that is not there is not recorded - and `keeping()` is
    // asked only after, so nothing of this module runs without one.
    if list == 0 || !keeping() {
        return;
    }
    let mut rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    // The list in use moves to the front: what a removal report is about is
    // the lists recorded last.
    let at = match rings.iter().position(|(l, _)| *l == list) {
        Some(i) => i,
        None => {
            rings.insert(0, (list, VecDeque::new()));
            if rings.len() > LISTS {
                rings.pop();
            }
            0
        }
    };
    if at != 0 {
        let entry = rings.remove(at);
        rings.insert(0, entry);
    }
    let ring = &mut rings[0].1;
    ring.push_back(op);
    while ring.len() > PER_LIST {
        ring.pop_front();
    }
}

/// Writes the rings into the log, once per run.
/// The last `max` operations recorded for `list`, oldest first (F130).
pub(crate) fn ring_of(list: usize, max: usize) -> Vec<Op> {
    let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    rings
        .iter()
        .find(|(known, _)| *known == list)
        .map(|(_, ring)| {
            let skip = ring.len().saturating_sub(max.min(PER_LIST));
            ring.iter().skip(skip).cloned().collect()
        })
        .unwrap_or_default()
}

pub(crate) fn dump() {
    if !on() || DUMPED.swap(true, Ordering::Relaxed) {
        return;
    }
    let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    if rings.is_empty() {
        eprintln!("hier bin ich: LETZTE keine Aufzeichnung");
        return;
    }
    for (no, (list, ring)) in rings.iter().enumerate() {
        eprintln!(
            "hier bin ich: LETZTE liste={no} kennung={list:#x} ops={} der letzten {PER_LIST}",
            ring.len()
        );
        for op in ring {
            match op.kind {
                "dispatch" => eprintln!(
                    "hier bin ich: LETZTE op=dispatch programm={} x={} y={} z={}",
                    op.program, op.numbers[0], op.numbers[1], op.numbers[2]
                ),
                "mesh" => eprintln!(
                    "hier bin ich: LETZTE op=mesh programm={} gruppen={}",
                    op.program, op.numbers[0]
                ),
                "indirekt" => eprintln!(
                    // F165: the kind in words - the numbers alone left open
                    // whether a record was a draw or an indexed draw.
                    "hier bin ich: LETZTE op=indirekt programm={} aufrufe={} argumente={} art={}",
                    op.program,
                    op.numbers[0],
                    op.numbers[1],
                    match op.numbers[2] {
                        0 => "draw",
                        1 => "indexed",
                        2 => "dispatch",
                        10 => "mesh",
                        _ => "andere",
                    }
                ),
                _ => eprintln!(
                    "hier bin ich: LETZTE op={} programm={} ecken={} instanzen={} ziel={}",
                    op.kind, op.program, op.numbers[0], op.numbers[1], op.target
                ),
            }
        }
    }
}

/// The rings as `(list, newest first)` - for a test, which cannot read a log.
#[cfg(test)]
pub(crate) fn snapshot() -> Vec<(usize, Vec<Op>)> {
    let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    rings
        .iter()
        .map(|(l, ring)| (*l, ring.iter().cloned().collect()))
        .collect()
}

/// A sample of the lines a removal report holds (a dry run has no removal).
#[cfg(test)]
pub(crate) fn sample_lines() {
    eprintln!("hier bin ich: LETZTE VICTORY_LAST_OPS=1 je-liste=64 listen=8");
    eprintln!("hier bin ich: LETZTE liste=0 kennung=0x1f2a3b4c ops=7 der letzten 64");
    eprintln!(
        "hier bin ich: LETZTE op=dispatch programm=8f3c1d20a1b2c3d4 x=120 y=68 z=1"
    );
    eprintln!(
        "hier bin ich: LETZTE op=draw programm=1df91ec8+2d0cace6 ecken=36 instanzen=1 ziel=f28 1920x1080"
    );
    eprintln!("hier bin ich: LETZTE keine Aufzeichnung");
}

/// The operations of the list touched last (`between` is unused: the ring is
/// per list, and the caller knows which list it means by its address only when
/// it recorded it). Kept for the removal report (F153aa).
pub(crate) fn last_of(_address: usize) -> Vec<Op> {
    let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    rings
        .last()
        .map(|(_, ring)| ring.iter().cloned().collect())
        .unwrap_or_default()
}

/// The operations of the list touched last, and its number.
pub(crate) fn newest() -> Option<(usize, Vec<Op>)> {
    let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
    rings.last().map(|(list, ring)| (*list, ring.iter().cloned().collect()))
}
