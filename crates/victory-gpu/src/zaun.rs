//! N4/Zaun — der Zaehler-Deckel fuer indirekte Dispatches und Draws
//! (`VICTORY_DISPATCH_CAP=<n>`, Vorgabe **AUS**).
//!
//! Warum: ein indirekter Zaehler kommt aus dem Speicher, nicht aus dem Befehl.
//! Der Titel schreibt ihn (oder schreibt ihn nicht, dann steht dort, was das
//! Gedaechtnis hielt), und die Karte fuehrt aus, was dort steht. In `w137` sind
//! die letzten Aufzeichnungen vor dem `device removed` ausschliesslich
//! `indirekt … art=dispatch` (`w137.txt:207166-207173`), und die vorhandene
//! Grenze ist weit: der Clamp-Shader laesst einem Draw-Record 2^26
//! Vertex-Instanzen (`indirect.rs`, `wucht.rs`) und einem Dispatch-Record 2^20
//! Gruppen (67 Mio. Threads) durch. Das ist legal und kostet die Karte
//! Minuten — Windows nimmt sie nach 60 s weg.
//!
//! Was dieser Deckel tut, wenn er an ist:
//!
//! | Pfad | Grenze | Ersatz |
//! |---|---|---|
//! | direkter Dispatch | `n` Threads (Vorgabe 100 Mio.) | Gruppen so gekuerzt, dass sie passen — die Form bleibt |
//! | direkter Draw/Mesh | `n` Threads und 1 Mio. Instanzen | Instanzen gekuerzt |
//!
//! Jede Ablehnung schreibt **eine** Zeile, einmal je (Art, Programm):
//!
//! ```text
//! hier bin ich: ZAUN dispatch programm=<hash> gruppen=65535x65535x1 count=274868101800
//!                deckel=100000000 altgrenze=67108864 ersatz=1562x1x1 quelle=direkt n=1
//! ```
//!
//! und am Laufende steht die Liste der Programme mit ihrer Zahl:
//! `hier bin ich: ZAUN liste=<hash>,… programme=<n> zeilen=<m> deckel=<n>`.
//!
//! Reine Diagnose plus Kuerzung: kein Zustand, kein Format, kein Cache-Schluessel
//! aendert sich; ohne den Schalter kommt jeder Aufruf unveraendert zurueck (die
//! Funktionen sind dann ein Zweig auf `None`).
//!
//! **Nicht angeschlossen in diesem Baum:** `dispatch`, `draw` und `summary`
//! haben hier keinen Aufrufer — der Auftrag nennt nur die
//! `ExecuteCommandLists`-Stellen (`abgabelisten.rs`), und der Zeichenweg
//! (`draw.rs`, `indirect.rs`) wird nicht umgebaut. Die Rechnung ist fertig und
//! geprueft, der Anschluss ist der naechste Schritt.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::Mutex;

/// Was ein Lauf je Aufruf zulaesst, in Threads (`VICTORY_DISPATCH_CAP`).
/// Ohne Wert oder mit einem unlesbaren Wert gilt [`DEFAULT_THREADS`].
pub(crate) const DEFAULT_THREADS: u64 = 100_000_000;

/// Die Vorgabe fuer Instanzen eines Draw-Records: 1 Mio.
pub(crate) const DEFAULT_INSTANCES: u32 = 1_000_000;

/// Der Schalter: `Some(threads)` wenn `VICTORY_DISPATCH_CAP` gesetzt und nicht
/// `0`/`off` ist, sonst `None` (**Vorgabe AUS**). `1`/`on`/`true` heisst *an mit
/// der Vorgabe* — nicht „ein Thread je Aufruf", was jeden Dispatch auf eine
/// Gruppe kuerzen wuerde.
fn cap_text() -> Option<u64> {
    let raw = std::env::var("VICTORY_DISPATCH_CAP").ok()?;
    let text = raw.trim().to_ascii_lowercase();
    if text.is_empty() || matches!(text.as_str(), "0" | "off" | "aus" | "nein" | "false" | "no") {
        return None;
    }
    if matches!(text.as_str(), "1" | "on" | "an" | "true" | "yes" | "ja") {
        return Some(DEFAULT_THREADS);
    }
    Some(parse(&text).unwrap_or(DEFAULT_THREADS))
}

/// wie [`cap_text`], einmal gelesen; die Startzeile kommt beim ersten Mal.
pub(crate) fn cap() -> Option<u64> {
    static CAP: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        let n = cap_text()?;
        eprintln!(
            "hier bin ich: ZAUN an=1 deckel={n} instanzen={DEFAULT_INSTANCES} (VICTORY_DISPATCH_CAP, indirekt + direkt)"
        );
        Some(n)
    })
}

/// Ob der Deckel laeuft.
pub(crate) fn on() -> bool {
    cap().is_some()
}

/// Die Zahl aus dem Schalter: dezimal oder `0x`-hexadezimal, sonst `None`.
fn parse(text: &str) -> Option<u64> {
    let text = text.trim();
    if text == "0" {
        return None;
    }
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok().filter(|n| *n > 0),
        None => text.parse::<u64>().ok().filter(|n| *n > 1),
    }
}

/// Das Arbeitsmass eines Aufrufs, wie die Grenzen es zaehlen: Threads.
fn threads(groups: [u32; 3], per_group: u32) -> u64 {
    let g = |n: u32| u64::from(n.max(1));
    g(groups[0]) * g(groups[1]) * g(groups[2]) * u64::from(per_group.max(1))
}

/// Die Gruppen gekuerzt, bis sie unter `allowed` Threads bleiben — die Form so
/// weit wie moeglich erhaltend (x zuerst, dann y, dann z).
pub(crate) fn cut_groups(groups: [u32; 3], per_group: u32, allowed: u64) -> [u32; 3] {
    let per = u64::from(per_group.max(1));
    let fits = (allowed / per).max(1);
    let mut cut = [groups[0].max(1), groups[1].max(1), groups[2].max(1)];
    let take_x = u64::from(cut[0]).min(fits);
    cut[0] = take_x as u32;
    let take_y = u64::from(cut[1]).min((fits / take_x).max(1));
    cut[1] = take_y as u32;
    let take_z = u64::from(cut[2]).min((fits / (take_x * take_y)).max(1));
    cut[2] = take_z as u32;
    cut
}

/// Die Instanzen eines Draws gekuerzt: erst an der Thread-Grenze, dann an
/// [`DEFAULT_INSTANCES`].
pub(crate) fn cut_instances(vertices: u32, instances: u32, allowed: u64) -> u32 {
    let by_threads = (allowed / u64::from(vertices.max(1))).max(1);
    let cut = u64::from(instances).min(by_threads).min(u64::from(DEFAULT_INSTANCES));
    cut as u32
}

/// Die bisherige Obergrenze fuer einen direkten Dispatch, in Threads: was
/// `work_clamp` ohne diesen Deckel zugelassen haette.
fn old_dispatch_bound() -> u64 {
    u64::from(crate::work_clamp::limit().unwrap_or(u32::MAX)) * 64
}

/// Die bisherige Obergrenze fuer einen Draw-Record: der Zeichen-Deckel
/// (`wucht::draw_cap`).
fn old_draw_bound() -> u64 {
    crate::wucht::draw_cap()
}

/// Programme, die einen Zaun ausgeloest haben (fuer die Schlusszeile).
static NAMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Wie viele Zaun-Zeilen es gab.
static LINES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Eine Zeile, einmal je (Art, Programm); die Schlusszeile zaehlt alles.
fn say(key: String, program: &str, line: String) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let first = !said.contains(&key);
    if first {
        let n = LINES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        // Ein Lauf darf nicht zulaufen: 64 Zeilen, danach nur noch die Zaehlung.
        if said.len() < 64 {
            eprintln!("hier bin ich: ZAUN {line} n={n}");
            said.push(key);
        }
        NAMED.lock().unwrap_or_else(|e| e.into_inner()).insert(program.to_owned());
    }
}

/// Ein direkter Dispatch: die Gruppen nach dem Deckel, mit einer Zeile, wenn
/// gekuerzt wurde. `per_group` sind die Threads je Gruppe des Programms,
/// `source` nennt den Pfad (`direkt`, `mesh`).
pub(crate) fn dispatch(
    program: &str,
    groups: [u32; 3],
    per_group: u32,
    source: &'static str,
) -> [u32; 3] {
    let Some(limit) = cap() else { return groups };
    let asked = threads(groups, per_group);
    if asked <= limit {
        return groups;
    }
    let cut = cut_groups(groups, per_group, limit);
    say(
        format!("dispatch {program} {source}"),
        program,
        format!(
            "dispatch programm={program} gruppen={}x{}x{} count={asked} threads={asked} deckel={limit} \
             altgrenze={} ersatz={}x{}x{} quelle={source}",
            groups[0],
            groups[1],
            groups[2],
            old_dispatch_bound(),
            cut[0],
            cut[1],
            cut[2]
        ),
    );
    cut
}

/// Ein Mesh-Dispatch: 128 Threads je Gruppe (`VICTORY_DISPATCH_CAP`).
pub(crate) fn mesh_groups(program: &str, groups: u32) -> u32 {
    dispatch(program, [groups, 1, 1], 128, "mesh")[0]
}

/// Ein direkter Draw: die Instanzen nach dem Deckel (Threads und
/// [`DEFAULT_INSTANCES`]), mit einer Zeile, wenn gekuerzt wurde.
pub(crate) fn draw(program: &str, vertices: u32, instances: u32, source: &'static str) -> u32 {
    let Some(limit) = cap() else { return instances };
    let asked = u64::from(vertices.max(1)) * u64::from(instances.max(1));
    if asked <= limit && instances <= DEFAULT_INSTANCES {
        return instances;
    }
    let cut = cut_instances(vertices, instances, limit);
    say(
        format!("draw {program} {source}"),
        program,
        format!(
            "draw programm={program} ecken={vertices} instanzen={instances} count={asked} deckel={limit} \
             instanzdeckel={DEFAULT_INSTANCES} altgrenze={} ersatz-instanzen={cut} quelle={source}",
            old_draw_bound()
        ),
    );
    cut
}

/// Die Schlusszeile: welche Programme einen Zaun ausgeloest haben, und wie viele
/// Zeilen es gab (der Zaehler, den ein A/B braucht).
pub(crate) fn summary() {
    if !on() {
        return;
    }
    let named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    let lines = LINES.load(std::sync::atomic::Ordering::Relaxed);
    if lines == 0 {
        eprintln!(
            "hier bin ich: ZAUN liste=- programme=0 zeilen=0 deckel={}",
            cap().unwrap_or(0)
        );
        return;
    }
    let list: Vec<&str> = named.iter().map(String::as_str).collect();
    eprintln!(
        "hier bin ich: ZAUN liste={} programme={} zeilen={lines} deckel={}",
        list.join(","),
        named.len(),
        cap().unwrap_or(0)
    );
}

/// Die Zahlen der Schlusszeile fuer einen Aufrufer, der sie selbst druckt.
pub(crate) fn totals() -> (u64, usize, Option<u64>) {
    (
        LINES.load(std::sync::atomic::Ordering::Relaxed),
        NAMED.lock().unwrap_or_else(|e| e.into_inner()).len(),
        cap(),
    )
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_INSTANCES, DEFAULT_THREADS, cut_groups, cut_instances, parse, threads};

    /// The switch reads decimal and hex, and refuses what turns it off. `1` and
    /// `on` mean "on with the default", not one thread.
    #[test]
    fn the_switch_parses_or_falls_back() {
        assert_eq!(parse("100000000"), Some(100_000_000));
        assert_eq!(parse(" 0x1000 "), Some(4096));
        assert_eq!(parse("0"), None);
        assert_eq!(parse("1"), None, "one thread would cut every call to a group");
        assert_eq!(parse("off"), None);
        assert_eq!(parse(""), None);
        assert_eq!(DEFAULT_THREADS, 100_000_000);
        assert_eq!(DEFAULT_INSTANCES, 1_000_000);
    }

    /// A dispatch over the cap keeps its shape and fits afterwards.
    #[test]
    fn a_dispatch_is_cut_to_the_cap() {
        let asked = [65_535, 65_535, 1];
        assert_eq!(threads(asked, 64), 274_869_518_400);
        let cut = cut_groups(asked, 64, DEFAULT_THREADS);
        assert!(threads(cut, 64) <= DEFAULT_THREADS, "{cut:?}");
        assert_eq!(cut[0], 65_535, "x stays as far as it fits");
        assert_eq!(cut[1], 23, "y takes the rest (100M/64/65535)");
        assert_eq!(cut[2], 1);
    }

    /// A draw is cut by threads and by the instance ceiling, whichever is
    /// tighter.
    #[test]
    fn a_draw_is_cut_by_threads_and_instances() {
        assert_eq!(cut_instances(1, 4_000_000, DEFAULT_THREADS), DEFAULT_INSTANCES);
        assert_eq!(cut_instances(1_000_000, 4_000_000, DEFAULT_THREADS), 100);
        assert_eq!(cut_instances(1024, 512, DEFAULT_THREADS), 512);
    }
}
