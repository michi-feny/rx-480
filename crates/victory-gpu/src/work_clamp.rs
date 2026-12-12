//! N4/Arbeitsdeckel — `VICTORY_WORK_CLAMP=<n>` (Vorgabe **AUS**): ein Aufruf
//! darf der Karte hoechstens so viel Arbeit abverlangen — `n` Gruppen eines
//! Dispatch, oder `n` Ecken-mal-Instanzen eines Draws.
//!
//! Warum: ein Zaehler, der auf dem Geraet legal ist, kann es trotzdem eine
//! Minute lang blockieren (Windows nimmt das Geraet danach weg, TDR). Der
//! Schalter beantwortet die Frage, ob **ein** Aufruf eine unsinnige Menge
//! Arbeit verlangt. Er kuerzt einen Aufruf nur, sonst aendert er nichts: kein
//! Cache-Schluessel bewegt sich, kein Zustand, kein Format, kein Speicher.
//!
//! **Vorgabe AUS heisst hier: [`limit`] gibt `None`, und niemand kuerzt.** Das
//! ist der Unterschied zum Herkunftsbaum, wo der Deckel seit F153cx (e200) ohne
//! Schalter bei 1.048.576 an war; in diesem Baum ist er eingetragen, nicht
//! aktiv.
//!
//! Jeder Deckel sagt eine Zeile, einmal je Programm:
//! `hier bin ich: WORK geklemmt art=mesh alt=<n> neu=<m> programm=<hash>`.
//!
//! **Nicht angeschlossen in diesem Baum:** der Mesh-Pfad, den dieser Baustein
//! im Herkunftsbaum kuerzt, hat hier keinen Aufrufer (der Auftrag nennt nur die
//! `ExecuteCommandLists`-Stellen und baut den Zeichenweg nicht um).

#![allow(dead_code)]

/// Wie viele verschiedene Programme je eine Zeile sagen duerfen (ein Lauf darf
/// nicht zulaufen).
const MOST_LINES: usize = 32;

/// `VICTORY_WORK_CLAMP=<n>` (Vorgabe **AUS**): die meiste Arbeit, die ein
/// Aufruf verlangen darf. Ohne Wert, mit `0` oder mit einem unlesbaren Wert:
/// `None` — kein Deckel.
pub(crate) fn limit() -> Option<u32> {
    static LIMIT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        let limit = std::env::var("VICTORY_WORK_CLAMP")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n > 0);
        if let Some(n) = limit {
            eprintln!(
                "hier bin ich: WORK an grenze={n} (gruppen je dispatch, ecken mal instanzen je draw)"
            );
        }
        limit
    })
}

/// Ob der Deckel laeuft.
pub(crate) fn on() -> bool {
    limit().is_some()
}

/// Ueber der Grenze wird ein Aufruf **verworfen**, nicht gekuerzt: ein
/// gekuerzter Dispatch zeichnet ein falsches Bild, ein verworfener laesst das
/// Bild schwarz, aber die Karte lebt. `programm` nennt ihn, `art` sagt, was
/// verworfen wurde.
pub(crate) fn refuse_work(label: &str, art: &'static str, work: u64) -> bool {
    let Some(limit) = limit() else { return false };
    if work <= u64::from(limit) {
        return false;
    }
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n <= 20 || n.is_multiple_of(500) {
        eprintln!(
            "hier bin ich: WORK verworfen wollte={work} grenze={limit} programm={label} art={art} f={} n={n}",
            crate::frames_begun()
        );
    }
    true
}

/// Die meisten Gruppen, die ein indirekter Mesh-Record verlangen darf: die
/// Obergrenze, die der Clamp-Shader einem Mesh-Record setzt.
pub(crate) const MESH_RECORD_GROUPS: u32 = 65_535;

/// Die Gruppen eines Mesh-Dispatch, auf die Grenze gekuerzt. Einmal je Programm
/// als `art=mesh` gemeldet.
pub(crate) fn mesh_groups(label: &str, groups: u32) -> u32 {
    let Some(limit) = limit() else {
        return groups;
    };
    let cut = cut_mesh_groups(limit, groups);
    if cut != groups {
        said("mesh", u64::from(groups), u64::from(cut), label);
    }
    cut
}

/// [`mesh_groups`]' Rechnung, ohne den Schalter (damit sie pruefbar ist).
fn cut_mesh_groups(limit: u32, groups: u32) -> u32 {
    if u64::from(groups) <= u64::from(limit) {
        return groups;
    }
    limit.max(1)
}

/// Die Gruppengrenze je Record eines indirekten Mesh-Durchlaufs von `records`
/// Records, damit alle zusammen in der Grenze bleiben (`None`, wenn der Deckel
/// aus ist). Jeder Record darf [`MESH_RECORD_GROUPS`] verlangen, `records`
/// Records also `records * MESH_RECORD_GROUPS` — die Menge, die die Grenze
/// begrenzt. Einmal je Programm als `art=mesh` gemeldet.
pub(crate) fn mesh_record_cap(label: &str, records: u32) -> Option<u32> {
    let limit = limit()?;
    let cap = cut_mesh_cap(limit, records)?;
    let neu = u64::from(records).saturating_mul(u64::from(cap));
    said(
        "mesh",
        u64::from(records).saturating_mul(u64::from(MESH_RECORD_GROUPS)),
        neu,
        label,
    );
    Some(cap)
}

/// [`mesh_record_cap`]' Rechnung, ohne den Schalter (damit sie pruefbar ist):
/// die meisten Gruppen je Record, oder `None`, wenn alle Records ohnehin
/// passen.
fn cut_mesh_cap(limit: u32, records: u32) -> Option<u32> {
    if records == 0 {
        return None;
    }
    let asked = u64::from(records).saturating_mul(u64::from(MESH_RECORD_GROUPS));
    if asked <= u64::from(limit) {
        return None;
    }
    Some((u64::from(limit) / u64::from(records)).max(1).min(u64::from(u32::MAX)) as u32)
}

/// Eine Zeile je (Art, Programm), hoechstens [`MOST_LINES`] Zeilen; der Rest
/// ist still (die Laeufe, auf die es ankommt, sehen die ersten Zeilen).
fn said(art: &str, asked: u64, clamped: u64, program: &str) {
    static SAID: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let key = (art.to_owned(), program.to_owned());
    if said.len() >= MOST_LINES || said.contains(&key) {
        return;
    }
    said.push(key);
    eprintln!("hier bin ich: WORK geklemmt art={art} alt={asked} neu={clamped} programm={program}");
}

#[cfg(test)]
mod tests {
    use super::{MESH_RECORD_GROUPS, cut_mesh_cap, cut_mesh_groups};

    /// F153e: a mesh dispatch is cut to the limit, one group is the least.
    #[test]
    fn a_mesh_dispatch_is_cut_to_the_limit() {
        assert_eq!(cut_mesh_groups(1000, 999), 999);
        assert_eq!(cut_mesh_groups(1000, 1000), 1000);
        assert_eq!(cut_mesh_groups(1000, 1001), 1000);
        assert_eq!(cut_mesh_groups(1, 4096), 1);
    }

    /// F153e: `records` records may ask `records * 65_535` groups, so each one
    /// is capped to what the limit allows for all of them.
    #[test]
    fn an_indirect_mesh_passes_records_are_capped_together() {
        assert_eq!(cut_mesh_cap(1 << 26, 0), None);
        assert_eq!(cut_mesh_cap(1 << 26, 1), None);
        assert_eq!(cut_mesh_cap(1 << 26, 1024), None);
        assert_eq!(cut_mesh_cap(1 << 20, 1024), Some(1024));
        assert_eq!(cut_mesh_cap(1024 * MESH_RECORD_GROUPS, 1024), None);
        assert_eq!(cut_mesh_cap(1024 * MESH_RECORD_GROUPS - 1, 1024), Some(65_534));
        assert_eq!(cut_mesh_cap(1024, 1024), Some(1));
    }

    /// N4: ohne den Schalter gibt es keinen Deckel — `limit()` bleibt `None`.
    #[test]
    fn without_the_switch_there_is_no_limit() {
        if std::env::var_os("VICTORY_WORK_CLAMP").is_none() {
            assert_eq!(super::limit(), None);
            assert!(!super::on());
            assert_eq!(super::mesh_groups("p", 4096), 4096);
            assert!(!super::refuse_work("p", "mesh", u64::MAX));
        }
    }
}
