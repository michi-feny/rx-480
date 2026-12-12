//! N4/Haenge-Melder — `VICTORY_HANG_WATCH=<ms>` (Vorgabe **AUS**: 0 oder nicht
//! gesetzt = heutiges Verhalten): der Name des Dispatches, der die Karte
//! umbringt.
//!
//! `w255` starb bei Frame 23.278 mit `hr=0x887A0006` (DEVICE_HUNG), ohne
//! Kaltbau-Sturm, ohne Zeitluecke > 0,2 s; DRED gibt bei uns keine Breadcrumbs
//! (`dred=0x80000004` = `DXGI_ERROR_UNSUPPORTED`). Wir wissen also nicht,
//! **welche** Arbeit haengt. Dieser Waechter fuehrt einen Ring der letzten 32
//! Kommandos und schreibt beim ersten Fence-Wart ueber der Zeitgrenze eine
//! Zeile mit dem Taeter und den vier Eintraegen davor:
//!
//! ```text
//! hier bin ich: HAENGTAETER nr=<n> art=<Draw|Dispatch|DispatchMesh> hash=<hex> gruppen=<n> gewartet=<ms> liste=<i> von=<k>
//! hier bin ich: HAENGTAETER dabei=[<art>:<hash>:<n>, …]   (die letzten 4)
//! ```
//!
//! **Regel (teuer gelernt): dieser Haken sperrt und stempelt nichts.** Alles
//! sind `Relaxed`-Atomics ohne Warten; der Ring wird nie allokiert (32 Slots,
//! je 6 Atomics), und eine Zeile wird nur beim Ueberschreiten der Grenze
//! gedruckt — einmal je Ziel.
//!
//! Kosten bei ausgeschaltetem Schalter: ein `OnceLock`-Load je Kommando
//! ([`kommando`]) und **null** auf dem Present/Submit-Weg, weil der Wart dort
//! wie bisher mit `INFINITE` laeuft ([`hung`] gibt sofort `false` zurueck).
//!
//! **Nicht angeschlossen in diesem Baum:** [`kommando`] und [`hung`] haben hier
//! keinen Aufrufer — der Auftrag nennt nur die `ExecuteCommandLists`-Stellen
//! und baut den Zeichenweg nicht um. Der Ring und seine Auswertung sind fertig
//! und geprueft; der Anschluss (Zeichnen/Abgeben) ist der naechste Schritt.

#![allow(dead_code)]

use std::sync::atomic::{AtomicU64, Ordering};

/// `VICTORY_HANG_WATCH=<ms>`; 0 oder nicht gesetzt: nichts wird notiert.
fn limit() -> u64 {
    static LIMIT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        let ms = std::env::var("VICTORY_HANG_WATCH")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if ms > 0 {
            eprintln!("hier bin ich: HAENGWACHE an grenze={ms} ms ring={RING} (nur beobachten)");
        }
        ms
    })
}

/// Die Zeitgrenze in Millisekunden; 0 heisst aus.
pub(crate) fn ms() -> u64 {
    limit()
}

pub(crate) fn on() -> bool {
    limit() > 0
}

/// Die Art als Zahl, wie [`kommando`] sie ablegt (0 Draw, 1 Dispatch, 2
/// DispatchMesh, 3 ExecuteIndirect).
pub(crate) const DRAW_KIND: u64 = 0;
pub(crate) const DISPATCH_KIND: u64 = 1;
pub(crate) const DISPATCH_MESH_KIND: u64 = 2;
pub(crate) const EXECUTE_INDIRECT_KIND: u64 = 3;

/// Die Art des Kommandos, wie sie in der Zeile steht.
pub(crate) const DRAW: &str = "Draw";
pub(crate) const DISPATCH: &str = "Dispatch";
pub(crate) const DISPATCH_MESH: &str = "DispatchMesh";
pub(crate) const EXECUTE_INDIRECT: &str = "ExecuteIndirect";

/// `gruppen` eines indirekten Aufrufs, dessen Argumentzahl nicht ohne Kopie
/// greifbar war: steht als `ind` in der Zeile.
pub(crate) const IND: u64 = u64::MAX;

/// Ein Ringplatz. `seq` wird zuletzt geschrieben (`Release`), damit ein Leser
/// einen halb geschriebenen Platz an seiner alten Nummer erkennt.
struct Slot {
    kind: AtomicU64,
    hash_a: AtomicU64,
    hash_b: AtomicU64,
    groups: AtomicU64,
    seq: AtomicU64,
}

impl Slot {
    const EMPTY: Slot = Slot {
        kind: AtomicU64::new(0),
        hash_a: AtomicU64::new(0),
        hash_b: AtomicU64::new(0),
        groups: AtomicU64::new(0),
        seq: AtomicU64::new(0),
    };
}

const RING: usize = 32;
static SLOTS: [Slot; RING] = [const { Slot::EMPTY }; RING];
/// Wie viele Kommandos bisher notiert wurden (laeuft monoton).
static IDX: AtomicU64 = AtomicU64::new(0);
/// Die Gruppen des Kommandos, das als naechstes notiert wird (0: unbekannt,
/// [`IND`]: indirekt, Zahl nicht greifbar).
static PENDING: AtomicU64 = AtomicU64::new(0);
/// Die Art, wenn sie nicht aus dem Aufruf kommt (0: aus dem Aufruf).
static PENDING_ART: AtomicU64 = AtomicU64::new(0);
/// Das Ziel, fuer das schon eine Zeile geschrieben wurde: **kein zweites
/// Warten, keine zweite Zeile**.
static REPORTED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Die Art eines Kommandos als Zahl (0 Draw, 1 Dispatch, 2 DispatchMesh,
/// 3 ExecuteIndirect).
pub(crate) fn kind_of(name: &str) -> u64 {
    match name {
        DISPATCH => 1,
        DISPATCH_MESH => 2,
        EXECUTE_INDIRECT => 3,
        _ => 0,
    }
}

fn name_of(kind: u64) -> &'static str {
    match kind {
        1 => DISPATCH,
        2 => DISPATCH_MESH,
        3 => EXECUTE_INDIRECT,
        _ => DRAW,
    }
}

/// Die Gruppen/Instanzen des Kommandos, das gleich folgt. Muss **vor**
/// [`kommando`] gesetzt werden; `kommando` nimmt den Wert wieder weg, damit er
/// nicht am naechsten Kommando klebt.
pub(crate) fn gruppen(n: u64) {
    if on() {
        PENDING.store(n, Ordering::Relaxed);
    }
}

/// Ein indirekter Aufruf geht in den Ring: seine Zahl ist nicht greifbar, also
/// steht dort `ind`.
pub(crate) fn indirekt() {
    if on() {
        PENDING_ART.store(3, Ordering::Relaxed);
        PENDING.store(IND, Ordering::Relaxed);
    }
}

/// Ein Kommando geht in die Liste: Art, Programm-Hash und Gruppen in den Ring.
pub(crate) fn kommando(art: u64, hash: &str) {
    if !on() {
        return;
    }
    let bytes = hash.as_bytes();
    let word = |at: usize| -> u64 {
        let mut b = [0u8; 8];
        for (i, slot) in b.iter_mut().enumerate() {
            if let Some(&c) = bytes.get(at + i) {
                *slot = c;
            }
        }
        u64::from_le_bytes(b)
    };
    let art = match PENDING_ART.swap(0, Ordering::Relaxed) {
        0 => art,
        other => other,
    };
    let n = IDX.fetch_add(1, Ordering::Relaxed);
    let slot = &SLOTS[(n as usize) % RING];
    let groups = PENDING.swap(0, Ordering::Relaxed);
    slot.kind.store(art, Ordering::Relaxed);
    slot.hash_a.store(word(0), Ordering::Relaxed);
    slot.hash_b.store(word(8), Ordering::Relaxed);
    slot.groups.store(groups, Ordering::Relaxed);
    slot.seq.store(n + 1, Ordering::Release);
}

/// Der Hash eines Platzes als Text (16 Zeichen, wie geloggt).
fn hash_of(slot: &Slot) -> String {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&slot.hash_a.load(Ordering::Relaxed).to_le_bytes());
    bytes[8..].copy_from_slice(&slot.hash_b.load(Ordering::Relaxed).to_le_bytes());
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Ob fuer dieses Ziel schon aufgegeben wurde (kein zweites Warten).
pub(crate) fn reported(target: u64) -> bool {
    REPORTED.load(Ordering::Relaxed) == target
}

/// Der Wart auf `target` ueberschritt die Grenze: eine Zeile, einmal je Ziel,
/// dann aufgeben. `true`, wenn sie geschrieben wurde.
pub(crate) fn hung(target: u64, waited_ms: u64) -> bool {
    if !on() || REPORTED.swap(target, Ordering::Relaxed) == target {
        return false;
    }
    let of = IDX.load(Ordering::Relaxed);
    // Der juengste Platz, dessen `seq` auch wirklich geschrieben ist.
    let mut newest = None;
    for i in 1..=RING as u64 {
        if i > of {
            break;
        }
        let n = of - i;
        let slot = &SLOTS[(n as usize) % RING];
        if slot.seq.load(Ordering::Acquire) == n + 1 {
            newest = Some((n, slot));
            break;
        }
    }
    let Some((n, slot)) = newest else {
        eprintln!(
            "hier bin ich: HAENGTAETER nr=? art=? hash=? gruppen=? gewartet={waited_ms} liste=0 von=0 (Ring leer)"
        );
        return true;
    };
    let groups = slot.groups.load(Ordering::Relaxed);
    let groups = if groups == IND { "ind".to_owned() } else { groups.to_string() };
    let kind = slot.kind.load(Ordering::Relaxed);
    eprintln!(
        "hier bin ich: HAENGTAETER nr={} art={} hash={} gruppen={groups} gewartet={waited_ms} liste={} von={}",
        n + 1,
        name_of(kind),
        hash_of(slot),
        (n % RING as u64) + 1,
        RING
    );
    // Die vier davor, der juengste zuerst.
    let mut said: Vec<String> = Vec::with_capacity(4);
    for i in 1..=4u64 {
        if i > n {
            break;
        }
        let m = n - i;
        let before = &SLOTS[(m as usize) % RING];
        if before.seq.load(Ordering::Acquire) != m + 1 {
            continue;
        }
        said.push(format!(
            "{}:{}:{}",
            name_of(before.kind.load(Ordering::Relaxed)),
            hash_of(before),
            before.groups.load(Ordering::Relaxed)
        ));
    }
    eprintln!("hier bin ich: HAENGTAETER dabei=[{}]", said.join(", "));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne `VICTORY_HANG_WATCH` notiert der Ring nichts und die Grenze ist 0.
    #[test]
    fn without_the_switch_nothing_is_noted() {
        if std::env::var_os("VICTORY_HANG_WATCH").is_some() {
            eprintln!("skipping: VICTORY_HANG_WATCH is set in this shell");
            return;
        }
        assert_eq!(ms(), 0);
        assert!(!on());
        let before = IDX.load(Ordering::Relaxed);
        gruppen(64);
        kommando(kind_of(DISPATCH), "0123456789abcdef");
        assert_eq!(IDX.load(Ordering::Relaxed), before);
        assert!(!hung(1, 1200));
    }

    /// The kind names and their numbers are the ones the line prints.
    #[test]
    fn the_kinds_round_trip() {
        for (name, n) in [(DRAW, 0), (DISPATCH, 1), (DISPATCH_MESH, 2), (EXECUTE_INDIRECT, 3)] {
            assert_eq!(kind_of(name), n);
            assert_eq!(name_of(n), name);
        }
        assert_eq!(kind_of("etwas anderes"), 0);
        assert_eq!(name_of(99), DRAW);
    }
}
