//! N7 (`VICTORY_MEMWER=1` / `VICTORY_MEMWACHS=1`, beide Vorgabe **AUS**):
//! **welcher Topf im Weltlauf waechst** — je Topf eine Zeile.
//!
//! Die erste Zeile ist die Kartenlinie (`karte: budget=… belegt=… linie=…
//! prozent=… abgelehnt=… abgelehnt_mb=… kopien=…/…`, aus
//! [`crate::mem_plateau::karte_line`] — mit `VICTORY_MEM_PLATEAU` schreibt
//! sie der OS-Zensus, dann hier nicht zweimal). Danach:
//!
//! Die Frage, die diese Datei beantwortet, ist nicht „was belegt ist" (das
//! beantworten `ledger` mit `VICTORY_VRAM_LEDGER`, `ram_census` mit
//! `VICTORY_RAM_CENSUS`, `recomp_mem` fuer die Titel-Seite und `copy_census`
//! fuer die Kopien — deren Zeilen bleiben hier **unveraendert**), sondern:
//! von dem privaten Kommit des Prozesses, **welcher benannte Topf** legt zu,
//! und **seit wann**.
//!
//! ```text
//! MEMWER f=<f> t=<sek> unit=bytes belegt_mb=<n> poete_mb=<n> titel_mb=<n> summe_ok=<ja|nein> poete=10 partition=1
//! topf: <name> belegt_mb=<n> delta_mb=<i> waechst_seit_f=<n>
//! ```
//!
//! Die zehn Toepfe, jeder aus einer Zahl, die der Baum **schon fuehrt**
//! (kein Zaehler dieser Datei, keine Aenderung an einem bestehenden; nur
//! daneben gestellt):
//!
//! | Topf | Quelle in diesem Baum | was es ist |
//! |---|---|---|
//! | `schatten` | `shadow::memory()[1]` | lebende Host-Kopien von Titel-Speicher |
//! | `kopien` | `shadow::memory()[5]` | vorgehaltene Schnappschuesse (Ruhevorrat) |
//! | `texturen` | `resource::HOST_TEXTURES[1]` | Host-Kopien der Titel-Texturen |
//! | `pool` | `pool::memory()[0] << 20 − texturen` | Texturbloecke, die **keine** Kopie deckt |
//! | `upload` | `pool::memory()[1] << 20` | Bloecke des Upload-Rings |
//! | `staging` | `texture::live_staging_bytes()` | lebende Staging-Puffer |
//! | `listen` | `host::ALIVE[2] + [4] + [7]` | Scratch und Upload-Puffer der Listen |
//! | `sichten` | `descriptor::views_kept()[2]` | Sicht-Tabelle und ihr Index (Schaetzung des Baums) |
//! | `shader` | `pipeline::kept()[1] + [3]` | Shader-Container und ihr Host-Code |
//! | `titel` | `belegt − die neun darueber` | der Rest: was der Titel selbst haelt |
//!
//! `pool` ist bewusst der **Ueberschuss** `Blockbytes − texturen`: die
//! Texturen werden aus den Bloecken geschnitten (`pool.rs`), `texturen +
//! Bloecke` zaehlte dieselben Bytes zweimal. `pso` (die Bibliotheksdatei aus
//! `pipeline::kept()[4]`) steht **nicht** in der Liste: sie ist gemappt und
//! damit kein privates Kommit — sie wuerde die Summe ueber `belegt` heben.
//!
//! `belegt` ist dasselbe private Kommit wie `[`crate::mem_plateau::private_bytes`]`
//! (dieselbe Abfrage wie `MEM wir=`) in MB. `titel_mb` ist der Rest
//! (`belegt − Summe der neun`); `summe_ok=ja`, solange die neun Toepfe
//! `belegt` nicht uebersteigen **und** der Rest hoechstens ein Zehntel von
//! `belegt` ist. `nein` heisst: ein Topf ist nicht gemessen oder zwei zaehlen
//! doppelt — dann ist die Zeile zu lesen wie sie steht.
//!
//! `delta_mb` ist die Aenderung gegen die **vorige Zeile** dieses Schalters;
//! `waechst_seit_f` ist der Frame, seit dem der Topf ohne Rueckgang zulegt
//! (`0` = er legt nicht zu). Takt: 1x/10 s mit `VICTORY_MEMWER=1`, sonst
//! 1x/60 s mit `VICTORY_MEMWACHS=1` (die lange Sicht auf die Frage „was legt
//! in einer Minute zu"). Beide an: die 10-s-Zeilen gelten, `delta_mb` ist
//! dann ein 10-s-Fenster. Hoechstens elf Zeilen je Takt.
//!
//! Nichts wird freigegeben, kein Deckel geaendert, nichts im Zeichenweg
//! gesperrt oder gewartet: ohne Schalter kostet [`tick`] zwei
//! `OnceLock`-Loads.
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Der Takt der Zeilen mit `VICTORY_MEMWER` (1x/10 s).
const TAKT_MS: u64 = 10_000;
/// Der Takt der Zeilen mit `VICTORY_MEMWACHS` allein (1x/60 s).
const WACHS_MS: u64 = 60_000;

/// Die zehn Toepfe, in der Reihenfolge der Zeile.
const POETE: [&str; 10] = [
    "schatten",
    "kopien",
    "texturen",
    "pool",
    "upload",
    "staging",
    "listen",
    "sichten",
    "shader",
    "titel",
];

/// `VICTORY_MEMWER=1` (Vorgabe AUS): 1x/10 s die Toepfe.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_MEMWER");
        if on {
            eprintln!(
                "hier bin ich: MEMWER an=1 takt=10s poete={} ({}) (belegt_mb je Topf, titel_mb = Rest, summe_ok, partition=1)",
                POETE.len(),
                POETE.join(","),
            );
        }
        on
    })
}

/// `VICTORY_MEMWACHS=1` (Vorgabe AUS): 1x/60 s dieselben Toepfe mit dem
/// laengeren Fenster — oder 1x/10 s, wenn `VICTORY_MEMWER` auch an ist.
pub(crate) fn wachs_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_MEMWACHS");
        if on {
            eprintln!(
                "hier bin ich: MEMWACHS an=1 takt=60s (delta_mb je Topf gegen die vorige Zeile; mit MEMWER zugleich 10s)"
            );
        }
        on
    })
}

/// Ob hier ueberhaupt etwas gewollt ist.
fn any() -> bool {
    on() || wachs_on()
}

/// Die neun gemessenen Toepfe und der Rest, alle in Bytes — plus, an
/// Stelle 10, der Rest (der aus `belegt` folgt und hier nicht gelesen wird).
fn werte() -> [u64; 10] {
    use std::sync::atomic::Ordering::Relaxed;
    // Die Bloecke beider Pools, in MiB (Texturen, Upload).
    let [texture_blocks_mib, upload_blocks_mib] = crate::pool::memory();
    // Die Host-Kopien der Titel-Texturen.
    let texturen = crate::resource::HOST_TEXTURES[1].load(Relaxed);
    // Die Schatten: [lebend, Bytes, Fenster, Fensterbytes, vorgehalten,
    // vorgehaltene Bytes].
    let shadows = crate::shadow::memory();
    // Der Scratch der Listen, die vorgehaltenen Chunks und die uebrigen
    // Upload-Puffer (dieselben Felder wie in der Speicherzeile des Hosts).
    let listen = crate::host::ALIVE[2].load(Relaxed)
        + crate::host::ALIVE[4].load(Relaxed)
        + crate::host::ALIVE[7].load(Relaxed);
    // Die Sicht-Tabelle und ihr Index (Schaetzung des Baums).
    let sichten = crate::descriptor::views_kept()[2];
    // Shader-Container und der Host-Code, in den sie uebersetzt wurden.
    let kept = crate::pipeline::kept();
    let shader = kept[1] + kept[3];
    // Der Topf, der nicht zurueckgibt: Blockbytes, die keine Kopie deckt.
    let pool = (texture_blocks_mib << 20).saturating_sub(texturen);
    [
        shadows[1],
        shadows[5],
        texturen,
        pool,
        upload_blocks_mib << 20,
        crate::texture::live_staging_bytes(),
        listen,
        sichten,
        shader,
        0,
    ]
}

/// Eine Messung der zehn Toepfe in MB, dazu `belegt` und der Rest.
#[derive(Clone, Copy)]
struct Stand {
    belegt: u64,
    /// MB je Topf; `poete[9]` ist der Rest und wird hier gesetzt.
    poete: [u64; 10],
}

impl Stand {
    fn messen() -> Self {
        // In Bytes rechnen, erst am Ende aufrunden: sonst zieht die Rundung
        // der neun Toepfe den Rest kuenstlich klein.
        let belegt_bytes = crate::mem_plateau::private_bytes();
        let werte = werte();
        let gemessen: u64 = werte[..9].iter().sum();
        // Der Rest ist, was keiner der neun haelt — nie negativ.
        let titel = belegt_bytes.saturating_sub(gemessen);
        let mb = crate::mem_plateau::ceil_mb;
        Self {
            belegt: mb(belegt_bytes),
            poete: [
                mb(werte[0]),
                mb(werte[1]),
                mb(werte[2]),
                mb(werte[3]),
                mb(werte[4]),
                mb(werte[5]),
                mb(werte[6]),
                mb(werte[7]),
                mb(werte[8]),
                mb(titel),
            ],
        }
    }

    /// Die Summe der neun gemessenen Toepfe, in MB.
    fn gemessen(&self) -> u64 {
        self.poete[..9].iter().sum()
    }

    /// `ja`, wenn die neun `belegt` nicht uebersteigen und der Rest hoechstens
    /// ein Zehntel von `belegt` ist.
    fn summe_ok(&self) -> bool {
        self.belegt > 0 && self.gemessen() <= self.belegt && self.poete[9] * 10 <= self.belegt
    }
}

/// Die letzte Zeile (Uhr) und der Wachstumsstand je Topf.
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<[crate::mem_plateau::Wachstum; 10]> =
    Mutex::new([crate::mem_plateau::Wachstum::NEU; 10]);

/// Ein presented frame: die Zeilen nach ihrem Takt. Ohne Schalter ein
/// `OnceLock`-Load und sonst nichts.
pub(crate) fn tick(frame: u64) {
    if !any() {
        return;
    }
    let takt = if on() { TAKT_MS } else { WACHS_MS };
    let now = crate::host::coarse_ms();
    let last = LAST_MS.load(Relaxed);
    if last != 0 && now.saturating_sub(last) < takt {
        return;
    }
    LAST_MS.store(now, Relaxed);
    // Die Kartenlinie steht vor den Toepfen; mit `VICTORY_MEM_PLATEAU`
    // schreibt sie schon der OS-Zensus, dann nicht zweimal.
    if !crate::mem_plateau::on() {
        crate::mem_plateau::karte_line();
    }
    let stand = Stand::messen();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // Die Kopfzeile sagt, ob die Toepfe zusammen `belegt` ergeben.
    eprintln!(
        "MEMWER f={frame} t={} unit=bytes belegt_mb={} poete_mb={} titel_mb={} summe_ok={} poete={} partition=1",
        now / 1000,
        stand.belegt,
        stand.gemessen(),
        stand.poete[9],
        if stand.summe_ok() { "ja" } else { "nein" },
        POETE.len(),
    );
    for (i, name) in POETE.iter().enumerate() {
        let (delta, seit) = state[i].sample(stand.poete[i], frame);
        crate::mem_plateau::topf(name, stand.poete[i], delta, seit);
    }
    drop(state);
}

#[cfg(test)]
mod tests {
    use super::{POETE, Stand};

    fn stand(belegt: u64, poete: [u64; 10]) -> Stand {
        Stand { belegt, poete }
    }

    /// Die neun Toepfe und der Rest ergeben zusammen `belegt` — und
    /// `summe_ok` bleibt `nein`, wenn der Rest mehr als ein Zehntel ist
    /// (dann ist ein Topf nicht gemessen) oder die Toepfe `belegt`
    /// uebersteigen (dann zaehlt einer doppelt).
    #[test]
    fn the_nine_pots_and_the_rest_make_what_is_used() {
        let s = stand(400, [10, 20, 30, 40, 50, 60, 70, 80, 0, 40]);
        assert_eq!(s.gemessen(), 360);
        assert!(s.summe_ok());
        let viele = stand(
            400,
            [100, 100, 100, 100, 100, 100, 100, 100, 100, 0],
        );
        assert!(s.gemessen() <= viele.belegt);
        assert!(!viele.summe_ok());
        let nichts = stand(0, [0; 10]);
        assert!(!nichts.summe_ok());
    }

    /// Die Toepfe stehen in der Reihenfolge der Zeile; der zehnte ist der
    /// Rest.
    #[test]
    fn the_pots_are_named_as_in_the_brief() {
        assert_eq!(
            POETE,
            [
                "schatten", "kopien", "texturen", "pool", "upload", "staging", "listen",
                "sichten", "shader", "titel"
            ]
        );
        assert_eq!(POETE.len(), 10);
    }
}