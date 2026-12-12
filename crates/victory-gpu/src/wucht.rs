//! N4/Wucht — `VICTORY_WUCHT_LOG=1` und `VICTORY_WUCHT_CLAMP=1` (beide Vorgabe
//! **AUS**): wie viel Arbeit ein Dispatch oder ein Draw der Karte abverlangt,
//! und ein Deckel in Threads.
//!
//! Ein Dispatch von 65.535 x 65.535 x 1 Gruppen ist **legal** — jede Achse liegt
//! in der Grenze der Konsole — und trotzdem 4,29 Mrd. Gruppen: die Karte
//! arbeitet Minuten und Windows setzt den Anzeigetreiber zurueck. Eine Pruefung
//! je Achse sieht das nie, deshalb misst dieser Baustein die Arbeit selbst:
//!
//! ```text
//! threads = x * y * z * threads_per_group   (Gruppen eines Mesh-Dispatch: 128)
//! threads = vertices * instances            (ein Draw)
//! ```
//!
//! Ueber [`max`] (Vorgabe 64 Mio., `VICTORY_WUCHT_MAX=<n>`) wird das Programm
//! einmal je Art benannt, und mit dem Deckel werden die Zaehler so gekuerzt,
//! dass die Arbeit passt. `WUCHT liste=<hash>,...` am Ende haelt jedes Programm,
//! das mehr verlangt hat — ein Log sagt also auch dann, wer es war, wenn sonst
//! nichts es sagte.
//!
//! Beobachtung und ein Deckel: an Zeichnen, Present und den Cache-Schluesseln
//! aendert sich nichts, und mit beiden Schaltern aus kommt jeder Aufruf so
//! zurueck, wie er kam.
//!
//! **Nicht angeschlossen in diesem Baum:** [`dispatch`], [`draw`] und
//! [`summary`] haben hier keinen Aufrufer — der Auftrag nennt nur die
//! `ExecuteCommandLists`-Stellen und baut den Zeichenweg nicht um.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::Mutex;

/// Die Arbeit, die ein Lauf einem Aufruf zugesteht, in Threads:
/// `VICTORY_WUCHT_MAX`, Vorgabe 64 Mio.
pub(crate) fn max() -> u64 {
    static MAX: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| max_value(std::env::var("VICTORY_WUCHT_MAX").ok().as_deref()))
}

/// Ein `VICTORY_WUCHT_MAX`-Wert ausgewertet: eine positive Zahl, sonst die
/// Vorgabe. **Rein**, damit ein Test nicht an [`max`]s Einmal-Lesen muss.
pub(crate) fn max_value(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_MAX)
}

/// Ein Schalterwert dieser Datei als an (`1` oder `on`). **Rein**.
pub(crate) fn switch_value(value: Option<&str>) -> bool {
    value.is_some_and(|v| v == "1" || v == "on")
}

/// Ob ein Dispatch mehr Arbeit verlangt, als [`max`] zulaesst — die
/// Entscheidung, die das Programm benennt (**rein**).
pub(crate) fn asks_too_much(groups: [u32; 3], threads_per_group: u32, max: u64) -> bool {
    let [x, y, z] = groups;
    u64::from(x) * u64::from(y) * u64::from(z) * u64::from(threads_per_group.max(1)) > max
}

/// Die Zaehler eines Dispatch so gekuerzt, dass `threads * threads_per_group <=
/// max` bleibt, die Form so weit wie moeglich erhalten. **Rein**.
pub(crate) fn cut_groups(groups: [u32; 3], threads_per_group: u32, max: u64) -> [u32; 3] {
    let [x, y, z] = groups;
    let per = u64::from(threads_per_group.max(1));
    let allowed = (max / per).max(1);
    let mut cut = [x.max(1), y.max(1), z.max(1)];
    let take_x = u64::from(cut[0]).min(allowed);
    cut[0] = take_x as u32;
    let take_y = u64::from(cut[1]).min((allowed / take_x).max(1));
    cut[1] = take_y as u32;
    let take_z = u64::from(cut[2]).min((allowed / (take_x * take_y)).max(1));
    cut[2] = take_z as u32;
    cut
}

/// Die Instanzen eines Draw so gekuerzt, dass `vertices * instances <= max`
/// bleibt. **Rein** (wie [`cut_groups`]).
pub(crate) fn cut_instances(vertices: u32, instances: u32, max: u64) -> u32 {
    let allowed = (max / u64::from(vertices.max(1))).max(1);
    u64::from(instances).min(allowed) as u32
}

/// 64 Millionen Threads.
pub(crate) const DEFAULT_MAX: u64 = 64 << 20;

/// `VICTORY_WUCHT_LOG=1`: die Zeile je Programm, das mehr verlangt. Einmal je
/// Lauf gelesen — ein Durchlauf der Prozessumgebung und ein `String` je Aufruf
/// stand auf jedem Draw und Dispatch.
pub(crate) fn log_on() -> bool {
    static LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOG.get_or_init(|| switch_value(std::env::var("VICTORY_WUCHT_LOG").ok().as_deref()))
}

/// `VICTORY_WUCHT_CLAMP=1`: die Zaehler werden auf [`max`] gekuerzt.
pub(crate) fn clamp_on() -> bool {
    static CLAMP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CLAMP.get_or_init(|| switch_value(std::env::var("VICTORY_WUCHT_CLAMP").ok().as_deref()))
}

/// Ob dieser Baustein ueberhaupt etwas taete. Aufrufer auf dem Zeichenweg bauen
/// fuer ihn ein Programm-Etikett — sie fragen das zuerst, damit ein
/// ausgeschalteter Schalter ein `OnceLock`-Load kostet und kein Etikett.
pub(crate) fn on() -> bool {
    log_on() || clamp_on()
}

/// F96: die drei Schalterwerte fuer die gemeinsame Startzeile eines Laufs.
pub(crate) fn switches() -> (bool, bool, u64) {
    (log_on(), clamp_on(), max())
}

/// Sagt einmal beim Start, ob etwas gemessen wird.
pub(crate) fn announce() {
    if log_on() || clamp_on() {
        eprintln!(
            "hier bin ich: WUCHT VICTORY_WUCHT_LOG={} VICTORY_WUCHT_CLAMP={} max={}",
            u8::from(log_on()),
            u8::from(clamp_on()),
            max()
        );
    }
}

/// Die Arbeit, die ein Draw-Record verlangen darf: 2^26 Ecken mal Instanzen,
/// oder — mit `VICTORY_WUCHT_CLAMP=1` — die Grenze des Laufs.
pub(crate) fn draw_cap() -> u64 {
    if clamp_on() { max() } else { 1 << 26 }
}

/// Die Programme, die mehr als [`max`] verlangt haben, je Art von Zeile.
static LOUD: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Die Programme insgesamt, fuer die Schlussliste.
static NAMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Sagt es einmal je Programm und Art und haelt das Programm fuer die Liste.
fn say_once(key: String, line: String, program: &str) {
    let mut loud = LOUD.lock().unwrap_or_else(|e| e.into_inner());
    let first = !loud.contains(&key);
    if first {
        loud.push(key);
    }
    drop(loud);
    let added = NAMED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(program.to_owned());
    if first && log_on() {
        eprintln!("hier bin ich: WUCHT {line}");
        // The list grows with every program found, so the last one in a log
        // is the run's end state.
        if added {
            summary();
        }
    }
}

/// Die Zaehler eines Dispatch nach dem Deckel (ohne `VICTORY_WUCHT_CLAMP`
/// unveraendert), und die Zeile, wenn er zu viel verlangt.
pub(crate) fn dispatch(
    program: &str,
    groups: [u32; 3],
    threads_per_group: u32,
    source: &'static str,
) -> [u32; 3] {
    if !log_on() && !clamp_on() {
        return groups;
    }
    let [x, y, z] = groups;
    let per = u64::from(threads_per_group.max(1));
    let threads = u64::from(x) * u64::from(y) * u64::from(z) * per;
    if threads <= max() {
        return groups;
    }
    say_once(
        format!("dispatch {} {source}", kind_key(x, y, z)),
        format!("programm={program} gruppen={x}x{y}x{z} threads={threads} quelle={source}"),
        program,
    );
    if !clamp_on() {
        return groups;
    }
    let cut = cut_groups(groups, threads_per_group, max());
    let cut_threads = u64::from(cut[0]) * u64::from(cut[1]) * u64::from(cut[2]) * per;
    say_once(
        format!("geklemmt {program} {source}"),
        format!(
            "geklemmt programm={program} von={x}x{y}x{z} an={}x{}x{} threads={cut_threads} quelle={source}",
            cut[0], cut[1], cut[2]
        ),
        program,
    );
    cut
}

/// Die Instanzen eines Draw nach dem Deckel, und die Zeile, wenn er zu viel
/// verlangt (`vertices * instances`).
pub(crate) fn draw(program: &str, vertices: u32, instances: u32, source: &'static str) -> u32 {
    if !log_on() && !clamp_on() {
        return instances;
    }
    let threads = u64::from(vertices) * u64::from(instances);
    if threads <= max() {
        return instances;
    }
    say_once(
        format!("draw {program} {vertices} {instances} {source}"),
        format!(
            "programm={program} ecken={vertices} instanzen={instances} threads={threads} quelle={source}"
        ),
        program,
    );
    if !clamp_on() {
        return instances;
    }
    let cut = cut_instances(vertices, instances, max());
    say_once(
        format!("geklemmt draw {program} {source}"),
        format!(
            "geklemmt programm={program} von-ecken={vertices} von-instanzen={instances} an-instanzen={cut} threads={} quelle={source}",
            u64::from(vertices) * u64::from(cut)
        ),
        program,
    );
    cut
}

/// Ein Schluessel, der verhindert, dass eine Dispatch-Form das Log fuellt.
fn kind_key(x: u32, y: u32, z: u32) -> String {
    let width = |n: u32| u8::from(n > 0) as u32 + u8::from(n > 1) as u32;
    format!("{}-{}-{}", width(x), width(y), width(z))
}

/// Die Schlussliste: jedes Programm, das mehr als [`max`] verlangt hat.
pub(crate) fn summary() {
    if !log_on() && !clamp_on() {
        return;
    }
    let named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    if named.is_empty() {
        return;
    }
    let list: Vec<&str> = named.iter().map(String::as_str).collect();
    eprintln!("hier bin ich: WUCHT liste={}", list.join(","));
}

/// Die Liste, wie ein Test sie liest.
#[cfg(test)]
pub(crate) fn named() -> Vec<String> {
    NAMED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// N4: ohne die beiden Schalter misst und kuerzt dieser Baustein nichts.
    #[test]
    fn without_the_switches_nothing_moves() {
        if std::env::var_os("VICTORY_WUCHT_LOG").is_some() || std::env::var_os("VICTORY_WUCHT_CLAMP").is_some() {
            eprintln!("skipping: a WUCHT switch is set in this shell");
            return;
        }
        assert!(!on());
        let many = [65_535u32, 65_535, 1];
        assert_eq!(dispatch("p", many, 64, "direkt"), many);
        assert_eq!(draw("p", 36, 4_000_000, "direkt"), 4_000_000);
        assert_eq!(draw_cap(), 1 << 26);
    }

    /// The value readers are pure: a positive number or the default, `1`/`on`
    /// only for the switches.
    #[test]
    fn the_values_are_pure() {
        assert_eq!(max_value(None), DEFAULT_MAX);
        assert_eq!(max_value(Some("0")), DEFAULT_MAX);
        assert_eq!(max_value(Some("viele")), DEFAULT_MAX);
        assert_eq!(max_value(Some("1048576")), 1_048_576);
        assert_eq!(max_value(Some(" 1048576 ")), 1_048_576);
        for on in ["1", "on"] {
            assert!(switch_value(Some(on)), "{on:?}");
        }
        for off in ["", "0", "off", "true", "yes"] {
            assert!(!switch_value(Some(off)), "{off:?}");
        }
        assert!(!switch_value(None));
    }

    /// A dispatch of 65,535 x 65,535 groups is legal and still too much; the
    /// clamp keeps the shape as far as it fits.
    #[test]
    fn a_dispatch_past_the_limit_is_cut() {
        let many = [65_535u32, 65_535, 1];
        assert!(asks_too_much(many, 64, DEFAULT_MAX));
        let cut = cut_groups(many, 64, DEFAULT_MAX);
        let threads =
            u64::from(cut[0]) * u64::from(cut[1]) * u64::from(cut[2]) * 64;
        assert!(threads <= DEFAULT_MAX, "{cut:?} -> {threads}");
        assert_eq!(cut[0], 65_535, "x stays as far as it fits");
        assert_eq!(cut[2], 1);
        // A dispatch inside the limit is not touched.
        let small = [16u32, 16, 1];
        assert!(!asks_too_much(small, 64, DEFAULT_MAX));
        assert_eq!(cut_groups(small, 64, DEFAULT_MAX), small);
        // A draw is cut by vertices times instances.
        assert_eq!(cut_instances(1_000_000, 4_000_000, DEFAULT_MAX), 67);
        assert_eq!(cut_instances(1024, 512, DEFAULT_MAX), 512);
    }

    /// One line per (kind, program): a second call with the same shape adds no
    /// line, a different shape does. The width is 0 (zero), 1 (one) or 2 (more
    /// than one).
    #[test]
    fn a_line_comes_once_per_kind_of_program() {
        assert_eq!(kind_key(65_535, 65_535, 1), "2-2-1");
        assert_eq!(kind_key(2, 2, 1), "2-2-1");
        assert_eq!(kind_key(0, 0, 0), "0-0-0");
        assert_eq!(kind_key(1, 1, 1), "1-1-1");
        assert_eq!(kind_key(65_535, 65_535, 1), kind_key(2, 2, 1));
        assert_ne!(kind_key(65_535, 1, 1), kind_key(65_535, 65_535, 1));
    }

    /// `named` is empty until something asked for more.
    #[test]
    fn nothing_is_named_without_a_call() {
        assert!(named().is_empty(), "{:?}", named());
    }
}
