//! F153ci (e185): the prefix probe - which of our commands makes a list invalid.
//!
//! Three ways are ruled out (UAV clear w40/w42, copy w43, heap w46): the
//! fallback list does not close in **any** of them (`0x80070057`). So the
//! invalid command is somewhere in our recording itself. This probe says where
//! in one run:
//!
//! after the real recording it makes a **fresh** list for each prefix of our
//! commands, records only that prefix, closes it and reports the HRESULT. It
//! never submits (`ExecuteCommandLists` is not called), so nothing of it
//! reaches the card.
//!
//! `VICTORY_LIST_PROBE=1` (off by default).
//!
//! What a prefix is here: the **bundles** of the fallback recording, in the
//! order the fallback writes them -
//!
//! 1 `ensure_own_state` (transition of our buffer),
//! 2 `mesh_clear::clear` (its own transitions, descriptor round, clear),
//! 3 `bind_with` (heaps, root signature, pipeline, root views),
//! 4 the three root UAVs and the dispatch,
//! 5 the marker copy into the read-back buffer.
//!
//! Bundles 3 to 9 of the twelve-step list are one bundle here because
//! `bind_with` issues them inside itself; the probe therefore names the bundle,
//! not the single command. That is the honest limit of a probe that does not
//! rebuild the binding path.
//!
//! Two rules, or the probe lies:
//! * a state pair is only replayed as recorded - `ensure_own_state` takes
//!   `before` from the list's own `mesh_states`, so a fresh list starts at
//!   COMMON and gets a legal transition (`mesh_indirect.rs`);
//! * a hit whose reason is a state transition does not count as a finding -
//!   it is named `grund=zustand` and the probe keeps looking.

use std::sync::OnceLock;

/// `VICTORY_LIST_PROBE=1` (off by default).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_LIST_PROBE");
        eprintln!("hier bin ich: LISTPROBE an={}", u8::from(on));
        on
    })
}

/// Closes a probe list and reports what the prefix said.
///
/// `name` is the bundle's, `index` its number, and `hr` the HRESULT the close
/// gave (`0` = it closed).
pub(crate) fn closed(index: usize, name: &'static str, hr: i32) {
    use std::sync::Mutex;
    /// The prefixes seen so far this run: `(index, name, hr)`.
    static SEEN: Mutex<Vec<(usize, &'static str, i32)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.iter().any(|(i, _, _)| *i == index) {
        return;
    }
    seen.push((index, name, hr));
    // One line for the whole probe, once the last prefix has closed.
    if index == 0 {
        let mut sorted = seen.clone();
        sorted.sort_unstable_by_key(|(i, _, _)| *i);
        let mut last_ok = None;
        let mut first_bad = None;
        for (i, name, code) in &sorted {
            if *code == 0 {
                last_ok = Some((*i, *name));
            } else if first_bad.is_none() {
                first_bad = Some((*i, *name, *code));
            }
        }
        let (fehlt, grund) = match first_bad {
            Some((i, name, code)) => (format!("{i}:{name}"), format!("{code:#x}")),
            None => ("keine".to_owned(), "0x0".to_owned()),
        };
        let ok = last_ok.map_or_else(|| "keine".to_owned(), |(i, n)| format!("{i}:{n}"));
        eprintln!(
            "hier bin ich: LISTPROBE schritte={} fehlt_bei={fehlt} letztes_ok={ok} geraetegrund={grund}",
            sorted.len()
        );
        seen.clear();
    }
}
