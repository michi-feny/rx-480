//! N8 (a) — was aus einem Shader geworden ist: angekommen, uebersetzt, oder
//! gescheitert; und was die Pipeline-Bibliothek damit gemacht hat.//!
//! Uebertragen aus `bau-neu26/crates/victory-gpu/src/shader_ablage.rs` (F153bl,
//! e164). Die Quelle zaehlt **abgelehnte Shader-Beschreibungen** je
//! Stream-Slot (`zeiger0`/`allones`/`ungemappt`/`laenge0`), weil ihr
//! `pipeline::copy` einen Zeiger prueft, den der Host nicht lesen kann. Diesen
//! Weg gibt es hier nicht: `pipeline::copy` (`pipeline.rs:843`) weist nur
//! `code.code.is_null() || code.size == 0` ab und sagt dazu nichts. Was hier
//! dieselbe Frage beantwortet — **welches Programm funktioniert nicht** — sind
//! die drei Stellen, die es hier gibt:
//!
//! * [`arrived`] — ein Shader-Container ist angekommen (`pipeline::shader`,
//!   `pipeline.rs:114`), je Stufe;
//! * [`translated`] — die Uebersetzung ist gelungen oder gescheitert
//!   (`Shader::translated`, `pipeline.rs:162`), je Stufe;
//! * [`stored`] — die Bibliothek hat eine gebaute Pipeline abgelegt oder
//!   abgelehnt, mit dem HRESULT (`pipeline/library.rs:616`, `StorePipeline`).
//!
//! Vorgabe **AUS** (`VICTORY_SHADERABLAGE=1`). Ohne den Schalter ist jeder
//! Haken ein `OnceLock`-Load und ein `bool`-Test.
//!
//! ```text
//! hier bin ich: SHADERABLAGE stufe=<stage> angekommen=<n> uebersetzt=<n> gescheitert=<n>
//! hier bin ich: SHADERABLAGE ablage abgelegt=<n> fehler=<n> hr=<0x…>
//! ```
//!
//! Beide Zeilen hoechstens einmal je 10 s, und nur wenn sich eine Zahl bewegt
//! hat.
//!
//! # N8 (0) — welche Programme **nicht uebersetzen**, je 10 s eine Zeile
//!
//! Nachtrag vom 07.12. (Lauf 131621): die Warm-Datei jenes Laufs listete 195
//! nicht uebersetzte Programme, **alle** aus einer Familie (`GS_VoxelizeGeneric`,
//! „GFX10 code at 0x0“), und im Log stand dazu nichts — die einzige Spur war
//! eine Datei, die nur beim Beenden entsteht. Eine solche Datei taugt nicht als
//! Messlatte. Darum zaehlt diese Sonde selbst, aus `Shader::translated`
//! (`pipeline.rs:162`):
//!
//! ```text
//! uebersetzung: fehlt=<n> familie=<name>:<n>[,<name>:<n>] erste=<hash>@<offset>
//! ```
//!
//! `familie` ist der haeufigste Bezeichner mit Stufen-Vorsilbe aus den
//! Zeichenketten des Containers (`PS_…`, `VS_…`, `GS_…`, `HS_…`, `DS_…`, `MS_…`,
//! `CS_…`) — **eine Vermutung aus den Bytes**, kein Symbol aus dem Uebersetzer;
//! `unbekannt`, wenn keine solche Zeichenkette vorkommt. `erste` ist Hash und
//! Offset des ersten Fehlers (`GFX10 code at <offset>`).
//!
//! `VICTORY_UEBERSETZUNG=1` (Vorgabe **AUS**) schaltet diese Zeile ein.
//!
//! # N8 (0b) — der Kopf des haeufigsten fehlenden Blobs, **eine** Zeile
//!
//! Beim ersten Fehler der meistgezaehlten Familie, einmal:
//!
//! ```text
//! uebersetzung: kopf laenge=<n> stufe=<stage> welle=<32|64|unbekannt> gfx10_0=<ja|nein> huelle=<ja|nein> programme=<n> erste16=<hex> programm=<hash> fehler=<text>
//! ```
//!
//! `laenge` sind die Bytes des Containers, `gfx10_0`, ob ein Programm des
//! Containers GFX10-Code **mit 0 Bytes** traegt, `huelle` ob der Container die
//! Xbox-Zusaetze (`XDAT`/`xbop`) traegt. Kein Eingriff in den Uebersetzer, kein
//! Versuch, die Stufe zu uebersetzen — nur Befund.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Eine Stufe und ihre drei Zahlen.
#[derive(Default, Clone, Copy)]
struct Stage {
    arrived: u64,
    translated: u64,
    failed: u64,
}

static STAGES: Mutex<Vec<(&'static str, Stage)>> = Mutex::new(Vec::new());
static STORED: AtomicU64 = AtomicU64::new(0);
static STORE_FAILED: AtomicU64 = AtomicU64::new(0);
static STORE_HR: AtomicU64 = AtomicU64::new(0);
static LAST_MS: AtomicU64 = AtomicU64::new(0);

/// `VICTORY_SHADERABLAGE=1` (Vorgabe **AUS**).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_SHADERABLAGE");
        if on {
            eprintln!("hier bin ich: SHADERABLAGE an (je 10 s, je Stufe eine Zeile)");
        }
        on
    })
}

/// Die Stufe in der Tabelle, angelegt beim ersten Mal (fuer den Test).
#[cfg(test)]
fn stage(name: &'static str) -> Stage {
    let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
    match stages.iter_mut().find(|(n, _)| *n == name) {
        Some((_, entry)) => *entry,
        None => {
            stages.push((name, Stage::default()));
            Stage::default()
        }
    }
}

/// Ein Shader-Container ist angekommen (`pipeline::shader`).
pub(crate) fn arrived(stage_name: &'static str) {
    if !on() {
        return;
    }
    {
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        match stages.iter_mut().find(|(n, _)| *n == stage_name) {
            Some((_, entry)) => entry.arrived += 1,
            None => stages.push((stage_name, Stage { arrived: 1, ..Default::default() })),
        }
    }
    roll();
}

/// Eine Uebersetzung ist gelungen oder gescheitert (`Shader::translated`).
pub(crate) fn translated(stage_name: &'static str, ok: bool) {
    if !on() {
        return;
    }
    {
        let mut stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        let entry = match stages.iter_mut().find(|(n, _)| *n == stage_name) {
            Some((_, entry)) => entry,
            None => {
                stages.push((stage_name, Stage::default()));
                &mut stages.last_mut().expect("just pushed").1
            }
        };
        if ok {
            entry.translated += 1;
        } else {
            entry.failed += 1;
        }
    }
    roll();
}

/// Die Bibliothek hat eine gebaute Pipeline abgelegt (`Ok`) oder abgelehnt
/// (`Err(hr)`), `pipeline/library.rs:616`.
pub(crate) fn stored(hr: i32) {
    if !on() {
        return;
    }
    if hr >= 0 {
        STORED.fetch_add(1, Ordering::Relaxed);
    } else {
        STORE_FAILED.fetch_add(1, Ordering::Relaxed);
        STORE_HR.store(hr as u32 as u64, Ordering::Relaxed);
    }
    roll();
}

/// Einmal je 10 s die Zeilen, wenn sich eine Zahl bewegt hat.
fn roll() {    let now = crate::host::now_ms();
    let last = LAST_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 10_000 {
        return;
    }
    if LAST_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let stages = {
        let stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
        stages.clone()
    };
    let mut order: Vec<(&'static str, Stage)> = stages;
    order.sort_unstable_by_key(|(_, s)| std::cmp::Reverse(s.arrived));
    for (name, s) in order {
        if s.arrived == 0 && s.translated == 0 && s.failed == 0 {
            continue;
        }
        eprintln!(
            "hier bin ich: SHADERABLAGE stufe={name} angekommen={} uebersetzt={} gescheitert={}",
            s.arrived, s.translated, s.failed
        );
    }
    let stored = STORED.load(Ordering::Relaxed);
    let failed = STORE_FAILED.load(Ordering::Relaxed);
    if stored > 0 || failed > 0 {
        eprintln!(
            "hier bin ich: SHADERABLAGE ablage abgelegt={stored} fehler={failed} hr={:#010x}",
            STORE_HR.load(Ordering::Relaxed)
        );
    }
}

/// Die Stufen-Zeile von Hand, fuer den Test.
#[cfg(test)]
pub(crate) fn stage_line(stage_name: &'static str) -> String {
    let stages = STAGES.lock().unwrap_or_else(|e| e.into_inner());
    match stages.iter().find(|(n, _)| *n == stage_name) {
        Some((name, s)) => format!(
            "SHADERABLAGE stufe={name} angekommen={} uebersetzt={} gescheitert={}",
            s.arrived, s.translated, s.failed
        ),
        None => format!("SHADERABLAGE stufe={stage_name} angekommen=0 uebersetzt=0 gescheitert=0"),
    }
}

/// `VICTORY_UEBERSETZUNG=1` (Vorgabe **AUS**): die Zeile der nicht
/// uebersetzten Programme und der Kopf des haeufigsten Blobs (N8 (0)/(0b)).
pub(crate) fn untranslated_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_UEBERSETZUNG");
        if on {
            eprintln!("hier bin ich: UEBERSETZUNG an (je 10 s eine Zeile, Familien aus den Bytes des Containers)");
        }
        on
    })
}

/// Fehlgeschlagene Uebersetzungen seit dem Start.
static UNTRANSLATED: AtomicU64 = AtomicU64::new(0);
/// Die Familien und ihre Zahlen.
static FAMILIES: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
/// Hash und Offset des ersten Fehlers.
static FIRST: Mutex<Option<(String, usize)>> = Mutex::new(None);
/// Ob die Kopfzeile schon stand.
static HEAD_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Der Offset aus einem Uebersetzerfehler (`GFX10 code at 0x1a4: …`), sonst 0.
fn offset_of(error: &str) -> usize {
    let Some((_, rest)) = error.split_once(" at 0x") else {
        return 0;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    usize::from_str_radix(&digits, 16).unwrap_or(0)
}

/// Die Stufen-Vorsilben, an denen ein Bezeichner als Programmname gilt.
const PREFIXES: [&str; 7] = ["PS_", "VS_", "GS_", "HS_", "DS_", "MS_", "CS_"];

/// Die Familie eines Containers: der haeufigste Bezeichner mit Stufen-Vorsilbe
/// aus seinen Zeichenketten, `unbekannt` wenn keiner vorkommt. Reine Vermutung
/// aus den Bytes — kein Symbol aus dem Uebersetzer.
fn family_of(container: &[u8]) -> String {
    let mut found: Vec<(String, u64)> = Vec::new();
    let mut run = String::new();
    let mut take = |run: &mut String, found: &mut Vec<(String, u64)>| {
        let name = std::mem::take(run);
        if name.len() < 4 || name.len() > 96 {
            return;
        }
        if !PREFIXES.iter().any(|p| name.starts_with(p)) {
            return;
        }
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return;
        }
        match found.iter().position(|(n, _)| *n == name) {
            Some(at) => found[at].1 += 1,
            None if found.len() < 32 => found.push((name, 1)),
            None => {}
        }
    };
    for &b in container.iter().take(1 << 20) {
        if b.is_ascii_alphanumeric() || b == b'_' {
            run.push(char::from(b));
        } else {
            take(&mut run, &mut found);
        }
    }
    take(&mut run, &mut found);
    found
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map_or_else(|| "unbekannt".to_owned(), |(name, _)| name)
}

/// N8 (0): ein Programm hat nicht uebersetzt. Gezaehlt je Familie, mit Hash und
/// Offset; die Zeile hoechstens einmal je 10 s.
pub(crate) fn untranslated(stage: &'static str, hash: &str, container: &[u8], error: &str) {
    if !untranslated_on() {
        return;
    }
    let offset = offset_of(error);
    let family = family_of(container);
    UNTRANSLATED.fetch_add(1, Ordering::Relaxed);
    {
        let mut families = FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
        match families.iter().position(|(n, _)| *n == family) {
            Some(at) => families[at].1 += 1,
            None if families.len() < 64 => families.push((family.clone(), 1)),
            None => {}
        }
    }
    {
        let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
        if first.is_none() {
            *first = Some((hash.to_owned(), offset));
        }
    }
    let now = crate::host::now_ms();
    let last = LAST_MS.load(Ordering::Relaxed);
    let due = last == 0 || now.saturating_sub(last) >= 10_000;
    if due && LAST_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        let total = UNTRANSLATED.load(Ordering::Relaxed);
        let (families, top) = {
            let families = FAMILIES.lock().unwrap_or_else(|e| e.into_inner());
            let mut sorted = families.clone();
            sorted.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            (sorted, families.iter().max_by_key(|(_, n)| *n).map(|(n, _)| n.clone()))
        };
        let list: Vec<String> = families.iter().map(|(n, c)| format!("{n}:{c}")).collect();
        let (first_hash, first_at) =
            FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
        eprintln!(
            "uebersetzung: fehlt={total} familie={} erste={first_hash}@{first_at}",
            list.join(",")
        );
        if let Some(top) = top
            && !HEAD_SAID.swap(true, Ordering::Relaxed)
        {
            eprintln!(
                "uebersetzung: kopf {} programm={first_hash} fehler={}",
                head(stage, container, &top),
                error.chars().take(80).collect::<String>()
            );
        }
    }
}

/// N8 (0b): der Kopf eines Containers in Worten — Laenge, Stufe, Wellenbreite,
/// GFX10-Code mit 0 Bytes, Xbox-Huelle, Programmzahl, erste 16 Bytes.
fn head(stage: &'static str, container: &[u8], _family: &str) -> String {
    use victory_shader::{Container, FourCC};
    let first16: String = container.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let Some(c) = Container::parse(container).ok() else {
        return format!(
            "laenge={} stufe={stage} welle=unbekannt gfx10_0=unbekannt huelle=unbekannt programme=0 erste16={first16}",
            container.len()
        );
    };
    let part = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC));
    let (huelle, programme, gfx10_0, welle) = match part {
        Some(part) => {
            let extras = victory_shader::dxil::DxilProgram::parse(part.data)
                .map(|p| p.xbox_extras())
                .unwrap_or_default();
            let huelle = if extras.xdat || extras.xbop { "ja" } else { "nein" };
            match victory_shader::native_programs(part.data) {
                Ok(programs) => {
                    let zero = programs.iter().any(|p| p.code.is_empty());
                    let wave = match programs.first() {
                        Some(p) if p.wave64 => "64",
                        Some(_) => "32",
                        None => "unbekannt",
                    };
                    (
                        huelle,
                        programs.len(),
                        if zero { "ja" } else { "nein" },
                        wave,
                    )
                }
                Err(_) => (huelle, 0, "unbekannt", "unbekannt"),
            }
        }
        None => ("nein", 0, "unbekannt", "unbekannt"),
    };
    format!(
        "laenge={} stufe={stage} welle={welle} gfx10_0={gfx10_0} huelle={huelle} programme={programme} erste16={first16}",
        container.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `stage` legt eine Stufe an und gibt ihre (leere) Zeile zurueck.
    #[test]
    fn a_stage_starts_empty() {
        let line = stage_line("test-stufe");
        assert!(line.contains("angekommen=0"), "{line}");
        assert!(line.contains("gescheitert=0"), "{line}");
    }

    /// Ohne Schalter zaehlt nichts — die Vorgabe ist AUS.
    #[test]
    fn off_by_default() {
        // Kein `VICTORY_SHADERABLAGE` in `cargo test`: der Schalter ist aus.
        if std::env::var_os("VICTORY_SHADERABLAGE").is_none() {
            assert!(!on());
        }
    }

    /// Der Offset wird aus dem Fehlertext gelesen (`GFX10 code at 0x0: …`).
    #[test]
    fn the_offset_comes_out_of_the_error() {
        assert_eq!(offset_of("GFX10 code at 0x0: unsupported opcode"), 0);
        assert_eq!(offset_of("GFX10 code at 0x1a4: reads a resource"), 0x1a4);
        assert_eq!(offset_of("malformed shader: truncated"), 0);
    }

    /// Die Familie wird aus den Zeichenketten des Containers gelesen: der
    /// haeufigste Bezeichner mit Stufen-Vorsilbe, sonst `unbekannt`.
    #[test]
    fn the_family_comes_out_of_the_strings() {
        let mut blob = Vec::new();
        blob.extend_from_slice(&[0u8; 8]);
        blob.extend_from_slice(b"GS_VoxelizeGeneric\0");
        blob.extend_from_slice(b"GS_VoxelizeGeneric\0");
        blob.extend_from_slice(b"PS_SomeOther\0");
        assert_eq!(family_of(&blob), "GS_VoxelizeGeneric");
        assert_eq!(family_of(b"DXBC\0"), "unbekannt");
    }
}
