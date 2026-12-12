//! N15 — **wie schnell** Pipelines gebaut werden: nur messen, nichts deckeln.
//!
//! Der Erststart uebersetzt 2.819 Shader in 43 Minuten (528 Mesh-Shader,
//! emuliert auf RDNA1) und baut dabei 2.030 Pipelines. Im Lauf sind es nur
//! 554, weil der Cache greift. Bis heute gibt es dazu **keine** Zahlen: nicht
//! wie viele Pipelines je Sekunde entstehen, nicht welche Kennung den
//! laengsten Einzelbau verursacht, nicht wie viele Anfragen warten. Genau das
//! schreibt dieses Modul mit.
//!
//! # Nur messen
//!
//! Kein Deckel, kein Abbruch, keine Wartezeit, keine Reihenfolge: das Modul
//! liest Zaehler und Zeitstempel und schreibt Zeilen. Es aendert **keinen**
//! Zustand des Pipeline-Baus. `PSO_BUDGET` und `AMD_COMPILER_HANG` sind am
//! 08.12. gestrichen, weil v0.3.3 selbst deckelt (`LASTING_PIPEWAIT`,
//! `LASTING_WAIT_MS`, `NONLASTING_WAIT_MS`, `DXCACHE_CAP_MB`) — deren Werte
//! stehen hier nur daneben, damit man sie zum Warten in Beziehung setzen kann.
//!
//! # Schalter
//!
//! `VICTORY_PIPEBAU_MESS=1` (auch `on`/`true`/`yes`), **Vorgabe AUS**. Ohne
//! Schalter kostet jeder Anschluss **einen** `AtomicU8`-Laden und kehrt um:
//! keine Sperre, keine Allokation, keine Zeile.
//!
//! # Anschlussstellen im Zielbaum
//!
//! * [`merke_bau`] — `pipeline::make::Pending::make` (`pipeline/make.rs`),
//!   direkt nach `library::note_time`, je wirklich gebauter Pipeline.
//! * [`super::pipeline::making`] / [`super::pipeline::wanted`] —
//!   die Wartenden, wie sie der Rahmen schon fuehrt (nicht neu erfunden).
//! * [`super::pipeline::n15_warte_grenzen`] — `LASTING_WAIT_MS` /
//!   `NONLASTING_WAIT_MS` ausgelesen, nicht nachgebaut.
//!
//! # Zeilen (zwei je 10 s, nie mehr)
//!
//! ```text
//! hier bin ich: PIPEBAU je_s=<n> gesamt=<n> laengster_ms=<n> wartend=<n>
//! hier bin ich: PIPEBAU-ART graf=<n> comp=<n> mesh=<n> laengster=<art> key=<kennung>
//!               gewollt=<n> grenze_kurz_ms=<n|aus> grenze_lang_ms=<n>
//! ```
//!
//! `je_s` ist der rollierende Wert ueber das Fenster seit der letzten Zeile
//! (also die Bau rate der letzten 10 s), `gesamt` die Summe des Laufs.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Abstand zweier Zeilen desselben Laufs.
const EVERY_MS: u64 = 10_000;

/// Der Name des Schalters (auch fuer die Zeile „an“).
const SCHALTER: &str = "VICTORY_PIPEBAU_MESS";

/// `0` = noch nicht gelesen, `1` = aus, `2` = an.
static AN: AtomicU8 = AtomicU8::new(0);

/// Ob `raw` den Schalter einschaltet: nur `1`/`on`/`true`/`yes`.
fn schalter_an(raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        None => false,
        Some(s) => matches!(s.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"),
    }
}

/// Ob gemessen wird (im Ruhezustand ein Laden und ein Vergleich).
#[inline]
pub(crate) fn ist_an() -> bool {
    match AN.load(Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let an = schalter_an(std::env::var(SCHALTER).ok().as_deref());
            AN.store(if an { 2 } else { 1 }, Relaxed);
            if an {
                eprintln!(
                    "hier bin ich: PIPEBAU an ({SCHALTER}) — zwei Zeilen je 10 s, kein Eingriff in den Bau"
                );
            }
            an
        }
    }
}

/// Millisekunden seit dem ersten Gebrauch dieses Moduls.
fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Die Bauart einer Pipeline, wie sie in der Zeile steht.
fn art_name(art: u8) -> &'static str {
    match art {
        1 => "compute",
        2 => "mesh",
        _ => "grafik",
    }
}

/// Was mitgeschrieben wird. Alle Felder sind Zaehler; `laengster_*` haelt den
/// einen Bau, der am laengsten gedauert hat.
#[derive(Clone)]
pub(crate) struct Stand {
    /// Alle wirklich gebauten Pipelines (Cache-Treffer im Treiber mitgezaehlt,
    /// wie `library::note_time` sie misst).
    gesamt: u64,
    /// Dieselben, nach Art: Grafik / Compute / Mesh.
    graf: u64,
    comp: u64,
    mesh: u64,
    /// Der laengste Einzelbau und seine Kennung.
    laengster_ms: u64,
    laengster_art: &'static str,
    laengster_key: String,
    /// Stand beim letzten Sprechen (fuer `je_s`).
    letzt_gesamt: u64,
    letzt_ms: u64,
}

impl Stand {
    const fn new() -> Self {
        Self {
            gesamt: 0,
            graf: 0,
            comp: 0,
            mesh: 0,
            laengster_ms: 0,
            laengster_art: "–",
            laengster_key: String::new(),
            letzt_gesamt: 0,
            letzt_ms: 0,
        }
    }

    /// Eine gebaute Pipeline (`art`: 0 Grafik, 1 Compute, 2 Mesh).
    fn merke(&mut self, key: &str, art: u8, ms: u64) {
        self.gesamt += 1;
        match art {
            1 => self.comp += 1,
            2 => self.mesh += 1,
            _ => self.graf += 1,
        }
        if ms > self.laengster_ms {
            self.laengster_ms = ms;
            self.laengster_art = art_name(art);
            self.laengster_key.clear();
            self.laengster_key.push_str(key);
        }
    }

    /// Ob jetzt eine Zeile faellig ist; setzt dabei den Fensteranfang.
    fn faellig(&mut self, now: u64) -> bool {
        if now < self.letzt_ms.saturating_add(EVERY_MS) {
            return false;
        }
        self.letzt_ms = now;
        true
    }
}

/// Die beiden Zeilen zu einem Stand.
fn zeilen(
    st: &Stand,
    je_s: u64,
    wartend: u64,
    gewollt: u64,
    grenzen: (Option<u64>, u64),
) -> [String; 2] {
    let (kurz, lang) = grenzen;
    let kurz = kurz.map_or_else(|| "aus".to_owned(), |ms| ms.to_string());
    let key = if st.laengster_key.is_empty() { "-" } else { st.laengster_key.as_str() };
    [
        format!(
            "hier bin ich: PIPEBAU je_s={je_s} gesamt={} laengster_ms={} wartend={wartend}",
            st.gesamt, st.laengster_ms
        ),
        format!(
            "hier bin ich: PIPEBAU-ART graf={} comp={} mesh={} laengster={} key={key} gewollt={gewollt} grenze_kurz_ms={kurz} grenze_lang_ms={lang}",
            st.graf, st.comp, st.mesh, st.laengster_art
        ),
    ]
}

/// Der eine Stand des Laufs (kein `Option`, damit im Ruhezustand nichts
/// angelegt wird: `Mutex::new(Stand::new())` ist `const`).
static ZAHLEN: Mutex<Stand> = Mutex::new(Stand::new());

/// Eine Pipeline ist gebaut: `art` 0 Grafik, 1 Compute, 2 Mesh, `ms` die
/// Dauer, `key` die Kennung, die den Bau verursacht hat.
///
/// Im Ruhezustand (Schalter aus) kehrt der Aufruf nach einem `AtomicU8`-Laden
/// um.
pub(crate) fn merke_bau(key: &str, art: u8, ms: u64) {
    if !ist_an() {
        return;
    }
    let lines = {
        let mut st = ZAHLEN.lock().unwrap_or_else(|e| e.into_inner());
        st.merke(key, art, ms);
        if !st.faellig(now_ms()) {
            return;
        }
        // `je_s` ueber das Fenster seit der letzten Zeile; der Zaehlerwechsel
        // wird erst hier gebucht, damit `faellig` das Fenster setzen konnte.
        let neu = st.gesamt.saturating_sub(st.letzt_gesamt);
        let fenster_ms = st.letzt_ms.max(1);
        st.letzt_gesamt = st.gesamt;
        let je_s = neu.saturating_mul(1000) / fenster_ms;
        zeilen(
            &st,
            je_s,
            super::pipeline::making(),
            super::pipeline::wanted(),
            super::pipeline::n15_warte_grenzen(),
        )
    };
    for line in lines {
        eprintln!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schalter_ist_nur_bei_1_on_true_yes_an() {
        for raw in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no"), Some("2")] {
            assert!(!schalter_an(raw), "{raw:?} darf nicht einschalten");
        }
        for raw in [Some("1"), Some("on"), Some("true"), Some("yes"), Some(" YES ")] {
            assert!(schalter_an(raw), "{raw:?} muss einschalten");
        }
    }

    #[test]
    fn kuenstliche_bauanfragen_geben_die_zeile() {
        let mut st = Stand::new();
        for i in 0..120u64 {
            // 120 Anfragen: 100 Grafik, 15 Compute, 5 Mesh; der laengste Bau
            // ist der Graphik-Bau Nummer 7 mit 3.400 ms.
            let (art, ms) = match i % 24 {
                7 => (0, 3_400),
                20 | 21 | 22 => (1, 40),
                23 => (2, 900),
                _ => (0, 12),
            };
            st.merke(&format!("key-{i:03}"), art, ms);
        }
        assert_eq!(st.gesamt, 120);
        assert_eq!(st.graf + st.comp + st.mesh, 120);
        assert_eq!((st.graf, st.comp, st.mesh), (100, 15, 5));
        assert_eq!(st.laengster_ms, 3_400);
        assert_eq!(st.laengster_art, "grafik");

        assert!(st.faellig(now_ms().max(EVERY_MS)));
        let lines = zeilen(&st, 12, 41, 7, (Some(50), 10_000));
        assert_eq!(
            lines[0],
            "hier bin ich: PIPEBAU je_s=12 gesamt=120 laengster_ms=3400 wartend=41"
        );
        assert_eq!(
            lines[1],
            "hier bin ich: PIPEBAU-ART graf=100 comp=15 mesh=5 laengster=grafik key=key-007 \
             gewollt=7 grenze_kurz_ms=50 grenze_lang_ms=10000"
        );
        for line in &lines {
            eprintln!("{line}");
        }

        // Mesh und Compute halten ihren eigenen laengsten Bau.
        let mut st = Stand::new();
        st.merke("m", 2, 700);
        st.merke("c", 1, 800);
        assert_eq!((st.laengster_ms, st.laengster_art, st.laengster_key.as_str()), (800, "compute", "c"));
        assert_eq!(st.graf, 0);
    }

    #[test]
    fn ohne_schalter_zaehlt_nichts_mit_schalter_schon() {
        // Vorgabe AUS: `merke_bau` darf nichts anfassen.
        AN.store(1, Relaxed);
        let vorher = ZAHLEN.lock().unwrap_or_else(|e| e.into_inner()).gesamt;
        for _ in 0..50 {
            merke_bau("egal", 0, 5);
        }
        assert_eq!(ZAHLEN.lock().unwrap_or_else(|e| e.into_inner()).gesamt, vorher);

        // Schalter an: die kuenstlichen Anfragen erscheinen im Zaehler, und
        // die Zeile geht ueber denselben Weg wie im Lauf nach draussen.
        AN.store(2, Relaxed);
        {
            let mut st = ZAHLEN.lock().unwrap_or_else(|e| e.into_inner());
            st.letzt_ms = 0; // naechste Zeile sofort faellig
        }
        for (i, (art, ms)) in [(0u8, 11u64), (1, 120), (2, 2_500), (0, 4)].iter().enumerate() {
            merke_bau(&format!("test-{i}"), *art, *ms);
        }
        let st = ZAHLEN.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(st.gesamt, vorher + 4);
        assert_eq!((st.graf, st.comp, st.mesh), (2, 1, 1));
        assert!(st.laengster_ms >= 2_500);
    }
}
