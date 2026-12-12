//! N12b — Kopier-Deckung: die Kopie deckt die **ganze** Sicht ab, und jede
//! Verweigerung hat einen Namen (`grund=subresource|format|groesse|deckung`).
//!
//! Worum es geht (`shadow.rs`, Zeile `buffer views off their copy's elements`):
//!
//! * Eine Puffer-Sicht, die **neben** den Elementen ihrer Host-Kopie liegt
//!   (ein Ringplatz, ein Parameterblock, eine Sicht von 12-Byte-Elementen auf
//!   16 Byte), kann D3D12 auf dieser Kopie nicht nennen. Upstream gibt ihr seit
//!   `shadow::exact` eine Kopie der **eigenen** Bytes (`VICTORY_VIEW_BYTES`,
//!   Vorgabe an). Das ist die Zahl `2.415` aus dem Messlauf: so viele Sichten
//!   fragen je Frame nach einer eigenen Kopie.
//! * Was dabei **nicht** geprueft wird: ob die Kopie, auf der die Sicht
//!   landet, die Sicht auch **ganz** enthaelt. `shadow::find` waehlt seine
//!   Kopie nach der Spanne, mit der es gefragt wurde; `view_home` bekommt
//!   danach eine **andere**, oft groessere Spanne (`start` bis
//!   `start + len`, gebildet aus `FirstElement`/`NumElements`). Liegt das Ende
//!   der Sicht hinter dem Ende der Kopie, liest der Shader dort, was hinter der
//!   Kopie im Puffer steht - im schlechtesten Fall Nullen, und aus Nullen
//!   werden entartete Dreiecke und farbige Einzelpixel.
//!
//! Dieses Modul schliesst genau diese Luecke, und es nennt die Gruende:
//!
//! 1. [`sicht`] (Haken in `descriptor::host::view_home`): deckt die Kopie die
//!    Sicht nicht ab, bekommt die Sicht eine Kopie ihrer **eigenen** Bytes ueber
//!    die ganze Spanne - lieber ein paar Bytes mehr kopieren als verweigern.
//! 2. [`anfrage`] (Haken in `shadow::exact`): die Kopie wird auf die ganze
//!    Sicht **aufgerundet** (Vielfaches von 16 Byte bzw. der Elementgroesse),
//!    damit kein Rand der Sicht neben der Kopie liegt. Und wenn eine Sicht
//!    trotzdem nicht bedient werden kann, wird der Grund gezaehlt:
//!    `groesse` (Laenge 0 oder ueber dem Deckel), `format` (die Sicht liegt
//!    nicht auf ihren Elementen: eine Kopie, die woanders anfaengt, wuerde die
//!    Bytes verschieben, die die Sicht liest), `deckung` (die Kopie deckt die
//!    Sicht nicht ab), `subresource` (fuer die Kopierpruefung der Texturseite
//!    reserviert, `kopiepruefung.rs` aus N2; in diesem Baum zaehlt er 0).
//! 3. [`anderswo`] (Haken in `draw.rs`): `blocks_shown_elsewhere` der Texturen,
//!    die nach ihrem Upload noch wechseln - gezaehlt und benannt, **ohne** das
//!    Timing anzufassen (das ist N1 `texnach`).
//!
//! Schalter: `VICTORY_COPYSUB=1` (Vorgabe **AUS**; nur `1`/`on`/`true`/`yes`).
//! Ohne den Schalter ist der Weg Byte fuer Byte wie vorher: ein
//! `OnceLock`-Blick und zurueck, keine Zaehlung, keine Zeile. Der Schalter
//! steht fuer sich: auch mit `VICTORY_VIEW_BYTES=0` bekommen dann **nur** die
//! nicht gedeckten Sichten eine eigene Kopie (die anderen bleiben null, wie
//! `VICTORY_VIEW_BYTES=0` es sagt).
//!
//! Ausgabe (hoechstens 9 Zeilen je 10 s, Takt aus der Frame-Zeile):
//!
//! ```text
//! kopiepruefung deckung: sichten=<n> gedeckt=<n> eigene=<n> verweigert=<n> grund=subresource:0 format:<n> groesse:<n> deckung:<n> (je Frame)
//! hier bin ich: KOPIEPRUEFUNG deckung art=sicht grund=deckung n=<n> letzte=0x<adresse>+<bytes>
//! kopiepruefung anderswo: <bloecke> bloecke in <texturen> texturen (hoechstens <n> an einer)
//! ```

use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::shadow::Shadow;

/// Derselbe Deckel wie in `shadow::exact`: groesser ist keine Sicht, die der
/// Titel absichtlich gebaut hat, sondern eine Sicht neben ihren Dwords.
const MOST: u64 = 64 << 20;

/// `VICTORY_COPYSUB=1`: Deckung pruefen und die Kopie auf die ganze Sicht
/// erweitern. Vorgabe **AUS**.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("VICTORY_COPYSUB").is_ok_and(|v| {
            let v = v.trim();
            v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
        });
        if on {
            eprintln!(
                "hier bin ich: COPYSUB an=1 (Kopier-Deckung: die Kopie deckt die ganze Sicht, jeder Verweigerung ihr Grund; hoechstens 9 Zeilen je 10 s)"
            );
        }
        on
    })
}

/// Warum eine Sicht keine deckende Kopie bekommen hat — die vier Namen der
/// Zaehlerzeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grund {
    /// Fuer die Texturseite der Kopierpruefung (`kopiepruefung.rs`, N2)
    /// reserviert: die Kopie betrifft nicht die Subresource der Sicht. In
    /// diesem Baum (Puffersichten) zaehlt er 0.
    Subresource,
    /// Die Sicht liegt nicht auf ihren Elementen (`element == 0`, oder der
    /// Abstand ist kein Vielfaches der Elementgroesse): eine Kopie, die
    /// woanders anfaengt, wuerde die Bytes verschieben, die die Sicht liest.
    Format,
    /// Laenge 0, oder ueber dem Deckel von [`MOST`].
    Groesse,
    /// Die Kopie deckt die Sicht nicht ab (sie beginnt davor oder endet
    /// davor) — der Fall, den dieses Modul heilt.
    Deckung,
}

impl Grund {
    const ALL: [Self; 4] = [Self::Subresource, Self::Format, Self::Groesse, Self::Deckung];

    fn index(self) -> usize {
        match self {
            Self::Subresource => 0,
            Self::Format => 1,
            Self::Groesse => 2,
            Self::Deckung => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Subresource => "subresource",
            Self::Format => "format",
            Self::Groesse => "groesse",
            Self::Deckung => "deckung",
        }
    }
}

/// Welcher Weg verweigert hat (die Art in der Zeile).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Art {
    /// `shadow::exact`: die Sicht fragte nach einer Kopie ihrer eigenen Bytes.
    Anfrage,
    /// `descriptor::host::view_home`: die Kopie deckte die Sicht nicht ab.
    Sicht,
}

impl Art {
    const ALL: [Self; 2] = [Self::Anfrage, Self::Sicht];

    fn index(self) -> usize {
        match self {
            Self::Anfrage => 0,
            Self::Sicht => 1,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Anfrage => "anfrage",
            Self::Sicht => "sicht",
        }
    }
}

/// Seit der letzten Zeile: gepruefte Sichten, gedeckte, mit eigener Kopie
/// bediente, und die Verweigerungen je Grund.
static GEPRUEFT: AtomicU64 = AtomicU64::new(0);
static GEDECKT: AtomicU64 = AtomicU64::new(0);
static EIGENE: AtomicU64 = AtomicU64::new(0);
/// Je Grund ([`Grund::index`]) alle Verweigerungen, und die mit aufgerundeter
/// Kopie bedienten Anfragen.
static VERWORFEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static AUFGERUNDET: AtomicU64 = AtomicU64::new(0);
static AUFGERUNDET_BYTES: AtomicU64 = AtomicU64::new(0);

/// `blocks_shown_elsewhere` der Texturen, die nach ihrem Upload noch wechseln.
static ANDERSWO_BLOECKE: AtomicU64 = AtomicU64::new(0);
static ANDERSWO_TEXTUREN: AtomicU64 = AtomicU64::new(0);
static ANDERSWO_MEISTE: AtomicU64 = AtomicU64::new(0);

/// Feste Plaetze fuer die Verweigerungszeilen: je (Art, Grund) einer. Der erste
/// Eintrag haelt `Art * 4 + Grund + 1`, `0` heisst frei; danach die Anzahl, die
/// letzte Adresse und die letzten Bytes. Kein Schloss, keine Allokation im
/// Sichtweg.
static PLATZ_KEY: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static PLATZ_N: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static PLATZ_ADDRESS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static PLATZ_BYTES: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

/// Wann die naechste Zeile faellig ist (`host::coarse_ms`, Millisekunden
/// seit dem Start; nicht `host::moment`, das Frames und Zehntelsekunden
/// packt).
static NEXT_MS: AtomicU64 = AtomicU64::new(0);

/// Die Deckung einer Sicht durch eine Kopie: `Ok(())`, wenn die ganze Spanne
/// `[start, start + len)` in `[copy_start, copy_start + copy_len)` liegt.
///
/// Rein rechnerisch und ueberlauffest: `start + len` wird sattelnd gebildet.
pub(crate) fn deckung(copy_start: u64, copy_len: u64, start: u64, len: u64) -> Result<(), Grund> {
    if len == 0 {
        return Err(Grund::Groesse);
    }
    let copy_end = copy_start.saturating_add(copy_len);
    let end = start.saturating_add(len);
    if start < copy_start || end > copy_end {
        Err(Grund::Deckung)
    } else {
        Ok(())
    }
}

/// Die Laenge, die eine Kopie fuer eine Sicht braucht: die ganze Sicht und ein
/// paar Bytes mehr, aufgerundet auf Vielfache von 16 Byte (was
/// `D3D12_BUFFER_*_FLAG_RAW` ohnehin verlangt) und, bei groesseren Elementen,
/// auf ein Vielfaches von Elementgroesse und 16. Nie ueber [`MOST`] hinaus.
pub(crate) fn erweitert(len: u64, element: u64) -> u64 {
    let step = if element > 16 { element.next_multiple_of(16) } else { 16 };
    match len.next_multiple_of(step) {
        more if more <= MOST => more,
        _ => len,
    }
}

/// Die Anfrage an `shadow::exact`, wie sie gestellt wird: `(address, len)` oder
/// `None` mit gezaehltem Grund.
pub(crate) fn anfrage(address: u64, len: u64) -> Option<(u64, u64)> {
    anfrage_mit(on(), address, len)
}

/// Wie [`anfrage`], mit ausdruecklichem Schalter (Tests).
pub(crate) fn anfrage_mit(an: bool, address: u64, len: u64) -> Option<(u64, u64)> {
    // Der alte Waechter von `shadow::exact`, unveraendert.
    let Some(grund) = refusal(address, len) else {
        if !an {
            return Some((address, len));
        }
        let more = erweitert(len, 4);
        if more != len {
            AUFGERUNDET.fetch_add(1, Relaxed);
            AUFGERUNDET_BYTES.fetch_add(more - len, Relaxed);
        }
        return Some((address, more));
    };
    if an {
        verworfen(Art::Anfrage, grund, address, len);
    }
    None
}

/// Welcher Grund einer Sicht die eigene Kopie verwehrt, ohne Schalter (der
/// Waechter von `shadow::exact`, `shadow.rs:7929`).
pub(crate) fn refusal(address: u64, len: u64) -> Option<Grund> {
    if len == 0 || len > MOST {
        return Some(Grund::Groesse);
    }
    // Drei Bytes Abstand gibt es nicht: eine Kopie, die auf 4 Byte aufrundet,
    // verschiebt genau die Bytes, die die Sicht liest.
    if !address.is_multiple_of(4) {
        return Some(Grund::Format);
    }
    None
}

/// Haken in `descriptor::host::view_home`: deckt die Kopie `shadow` die Sicht
/// `[start, start + len)` nicht ab, kommt sie mit einer Kopie ihrer **eigenen**
/// Bytes ueber die ganze Spanne zurueck. `None` heisst: alles wie vorher.
///
/// `element` ist die Elementgroesse der Sicht (`0`, wenn das Format keine hat),
/// `unordered` sagt, dass Shader in diesen Puffer schreiben: eine solche Sicht
/// wird **nie** auf eine eigene Kopie umgehaengt, sonst fehlten ihre
/// UAV-Schreibungen in der Kopie, auf der die anderen Sichten sitzen.
pub(crate) fn sicht(shadow: &Arc<Shadow>, start: u64, len: u64, element: u64, unordered: bool) -> Option<Arc<Shadow>> {
    if !on() {
        return None;
    }
    sicht_mit(true, shadow, start, len, element, unordered)
}

/// Wie [`sicht`], mit ausdruecklichem Schalter (Tests brauchen eine echte
/// Kopie und damit die Karte; hier steht der Weg trotzdem ganz).
pub(crate) fn sicht_mit(
    an: bool,
    shadow: &Arc<Shadow>,
    start: u64,
    len: u64,
    element: u64,
    unordered: bool,
) -> Option<Arc<Shadow>> {
    if !an {
        return None;
    }
    // In place liest die Karte den Titelspeicher selbst: nichts zu decken.
    if len == 0 || shadow.in_place() {
        return None;
    }
    let (copy_start, copy_len) = shadow.span();
    GEPRUEFT.fetch_add(1, Relaxed);
    match deckung(copy_start, copy_len, start, len) {
        Ok(()) => {
            GEDECKT.fetch_add(1, Relaxed);
            None
        }
        Err(grund) => {
            // Lieber ein paar Bytes mehr kopieren als verweigern: die eigene
            // Kopie ueber die ganze Sicht (plus Rand) stellt die Sicht auf
            // ihre eigenen Bytes, wo sie immer ganz drin liegt.
            if grund == Grund::Deckung
                && !unordered
                && !shadow.written()
                && let Some(home) = crate::shadow::exact(start, erweitert(len, element))
            {
                EIGENE.fetch_add(1, Relaxed);
                return Some(home);
            }
            // `deckung` ohne eigene Kopie (ein Puffer, in den Shader
            // schreiben) und `groesse`/`format` (die Sicht ist selbst nicht
            // bedienbar) bleiben verweigert — aber nicht mehr stumm.
            verworfen(Art::Sicht, grund, start, len);
            None
        }
    }
}

/// Haken in `draw.rs`: eine Textur wechselte nach ihrem Upload und ihre Bloecke
/// stehen auch an anderen Adressen (`blocks_shown_elsewhere`). Nur zaehlen.
pub(crate) fn anderswo(bloecke: usize) {
    if !on() {
        return;
    }
    ANDERSWO_TEXTUREN.fetch_add(1, Relaxed);
    ANDERSWO_BLOECKE.fetch_add(bloecke as u64, Relaxed);
    ANDERSWO_MEISTE.fetch_max(bloecke as u64, Relaxed);
}

/// Eine Verweigerung zaehlen und (hoechstens einmal je Art und Grund) merken.
fn verworfen(art: Art, grund: Grund, address: u64, len: u64) {
    VERWORFEN[grund.index()].fetch_add(1, Relaxed);
    let key = (art.index() * 4 + grund.index() + 1) as u64;
    for i in 0..PLATZ_KEY.len() {
        let at = PLATZ_KEY[i].load(Relaxed);
        if at == key {
            PLATZ_N[i].fetch_add(1, Relaxed);
            PLATZ_ADDRESS[i].store(address, Relaxed);
            PLATZ_BYTES[i].store(len, Relaxed);
            return;
        }
        if at == 0 && PLATZ_KEY[i].compare_exchange(0, key, Relaxed, Relaxed).is_ok() {
            PLATZ_N[i].fetch_add(1, Relaxed);
            PLATZ_ADDRESS[i].store(address, Relaxed);
            PLATZ_BYTES[i].store(len, Relaxed);
            return;
        }
    }
}

/// Haken in der Frame-Zeile (`host.rs`, neben `shadow::exact_line`): die
/// Zaehlerzeile, hoechstens einmal je 10 s. Ohne Schalter: ein
/// `OnceLock`-Blick und zurueck.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let now = crate::host::coarse_ms();
    let due = NEXT_MS.load(Relaxed);
    if now < due || NEXT_MS.compare_exchange(due, now + 10_000, Relaxed, Relaxed).is_err() {
        return;
    }
    let per = |v: u64| v as f64 / frames.max(1.0);
    let zahlen = Grund::ALL.map(|g| VERWORFEN[g.index()].swap(0, Relaxed));
    let sichten = GEPRUEFT.swap(0, Relaxed);
    let gedeckt = GEDECKT.swap(0, Relaxed);
    let eigene = EIGENE.swap(0, Relaxed);
    let auf = AUFGERUNDET.swap(0, Relaxed);
    let auf_bytes = AUFGERUNDET_BYTES.swap(0, Relaxed);
    let anderswo_bloecke = ANDERSWO_BLOECKE.swap(0, Relaxed);
    let anderswo_texturen = ANDERSWO_TEXTUREN.swap(0, Relaxed);
    let anderswo_meiste = ANDERSWO_MEISTE.swap(0, Relaxed);
    eprintln!(
        "kopiepruefung deckung: sichten={:.1} gedeckt={:.1} eigene={:.1} aufgerundet={} (+{} B) verweigert={:.1} grund=subresource:{} format:{} groesse:{} deckung:{} (je Frame, {frames:.0} Frames)",
        per(sichten),
        per(gedeckt),
        per(eigene),
        auf,
        auf_bytes,
        per(zahlen.iter().sum()),
        zahlen[0],
        zahlen[1],
        zahlen[2],
        zahlen[3],
    );
    for i in 0..PLATZ_KEY.len() {
        let key = PLATZ_KEY[i].swap(0, Relaxed);
        if key == 0 {
            continue;
        }
        let art = Art::ALL[((key - 1) / 4) as usize].name();
        let grund = Grund::ALL[((key - 1) % 4) as usize].name();
        let n = PLATZ_N[i].swap(0, Relaxed);
        let address = PLATZ_ADDRESS[i].load(Relaxed);
        let bytes = PLATZ_BYTES[i].load(Relaxed);
        eprintln!("hier bin ich: KOPIEPRUEFUNG deckung art={art} grund={grund} n={n} letzte={address:#x}+{bytes:#x}");
    }
    if anderswo_texturen > 0 {
        eprintln!(
            "kopiepruefung anderswo: {anderswo_bloecke} bloecke in {anderswo_texturen} texturen wechselten nach ihrem Upload (hoechstens {anderswo_meiste} an einer; Timing unberuehrt, das ist texnach)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Art, Grund, MOST, anfrage_mit, deckung, erweitert, refusal, verworfen};

    #[test]
    fn copy_holds_view_only_inside_its_span() {
        // (copy_start, copy_len, start, len, expected)
        let cases = [
            (0x1000, 0x1000, 0x1000, 0x100, Ok(())),
            (0x1000, 0x1000, 0x1080, 0x80, Ok(())),
            // The tail is outside by one byte: the copy is a byte short.
            (0x1000, 0x1000, 0x1F80, 0x81, Err(Grund::Deckung)),
            // The view begins before the copy.
            (0x1000, 0x1000, 0x0FF0, 0x20, Err(Grund::Deckung)),
            // Empty view: nothing to cover.
            (0x1000, 0x1000, 0x1000, 0, Err(Grund::Groesse)),
            // A span that would wrap must not pass as covered.
            (0x1000, 0x1000, u64::MAX - 8, 0x100, Err(Grund::Deckung)),
            // A view of a placed copy that begins at an offset.
            (0x2000, 0x40, 0x2010, 0x30, Ok(())),
        ];
        for (copy_start, copy_len, start, len, want) in cases {
            assert_eq!(deckung(copy_start, copy_len, start, len), want, "{copy_start:#x}+{copy_len:#x} view {start:#x}+{len:#x}");
        }
    }

    #[test]
    fn the_old_guard_is_unchanged_without_the_switch() {
        // What `shadow::exact` refuses today, and why.
        assert_eq!(anfrage_mit(false, 0x1000, 0x100), Some((0x1000, 0x100)));
        assert_eq!(anfrage_mit(false, 0x1000, 0), None);
        assert_eq!(anfrage_mit(false, 0x1000, MOST + 1), None);
        assert_eq!(anfrage_mit(false, 0x1002, 0x100), None);
        assert_eq!(refusal(0x1000, 0), Some(Grund::Groesse));
        assert_eq!(refusal(0x1000, MOST + 1), Some(Grund::Groesse));
        assert_eq!(refusal(0x1002, 0x10), Some(Grund::Format));
        assert_eq!(refusal(0x1000, 0x10), None);
    }

    #[test]
    fn the_switch_makes_the_copy_hold_the_whole_view() {
        // A view of 12 bytes at an address on its elements: the copy gets 16
        // bytes, so its last element is complete.
        assert_eq!(anfrage_mit(true, 0x1000, 12), Some((0x1000, 16)));
        assert_eq!(erweitert(12, 4), 16);
        assert_eq!(erweitert(16, 4), 16);
        assert_eq!(erweitert(17, 4), 32);
        // 24-byte elements round up to 32: the whole view and a little more.
        assert_eq!(erweitert(24, 24), 32);
        assert_eq!(erweitert(1, 0), 16);
        // Never past the cap `shadow::exact` keeps.
        assert_eq!(erweitert(MOST, 4), MOST);
        // A view that still cannot be placed on its elements is still refused,
        // only now with its reason.
        assert_eq!(anfrage_mit(true, 0x1002, 0x10), None);
        assert_eq!(anfrage_mit(true, 0x1000, MOST + 1), None);
    }

    #[test]
    fn covering_copies_leave_no_view_outside_its_copy() {
        // Run 212123 counted 2,415 askings per frame for copies of a view's own
        // bytes (buffer views off their copy's elements). These are askings,
        // not refusals: with `VICTORY_VIEW_BYTES` on, upstream already serves
        // them with a copy. What neither path checked is whether the copy the
        // view lands on holds the WHOLE view, and that is the part that drops
        // here. Modelled as: 2,415 views of 128 bytes; every seventh lands on a
        // copy whose range was the one the lookup asked for, 100 bytes short of
        // what the view reads.
        const VIEWS: u64 = 2_415;
        const LEN: u64 = 128;
        let mut short = 0u64;
        let mut covered = 0u64;
        for i in 0..VIEWS {
            let start = 0x1_0000 + i * 256;
            let copy_start = start & !0xFFF;
            let missing = if i % 7 == 0 { 100 } else { 0 };
            let copy_len = (start - copy_start) + LEN - missing;
            if deckung(copy_start, copy_len, start, LEN).is_err() {
                short += 1;
                // With the switch: a copy of the view's own bytes over the whole
                // view, asked for with the length rounded up - and it covers.
                let (at, bytes) = anfrage_mit(true, start, LEN).expect("a view on its dwords is copied");
                assert_eq!(at, start);
                assert!(bytes >= LEN);
                assert_eq!(deckung(at, bytes, start, LEN), Ok(()));
                covered += 1;
            }
        }
        // The model has to produce shortages at all, or it proves nothing.
        assert!(short > 0, "the model found no view outside its copy");
        assert_eq!(short, covered, "not every uncovered view got a covering copy");
        // And every copy the switch asks for holds its view, whatever its length.
        for len in [1u64, 4, 12, 16, 100, 4096] {
            let at = 0x8000 + len * 3;
            let more = erweitert(len, 4);
            assert_eq!(deckung(at, more, at, len), Ok(()), "len {len}");
        }
    }

    #[test]
    fn every_refusal_pair_gets_its_own_slot() {
        // The counters are static: 2 kinds x 4 reasons is exactly the number of
        // slots, so each pair lands in a slot of its own and says its own
        // "last seen"
        let before: [u64; 4] = std::array::from_fn(|i| super::VERWORFEN[i].load(std::sync::atomic::Ordering::Relaxed));
        let mut seen: Vec<u64> = Vec::new();
        for art in Art::ALL {
            for grund in Grund::ALL {
                let address = 0x10_0000 + (art.index() * 4 + grund.index()) as u64 * 0x1000;
                verworfen(art, grund, address, 0x20);
                let key = (art.index() * 4 + grund.index() + 1) as u64;
                assert!(!seen.contains(&key), "{key} shares a slot");
                seen.push(key);
            }
        }
        assert_eq!(seen.len(), super::PLATZ_KEY.len());
        for i in 0..super::PLATZ_KEY.len() {
            assert_ne!(super::PLATZ_KEY[i].load(std::sync::atomic::Ordering::Relaxed), 0, "slot {i} stayed free");
        }
        for (i, grund) in Grund::ALL.iter().enumerate() {
            let after = super::VERWORFEN[grund.index()].load(std::sync::atomic::Ordering::Relaxed);
            assert!(after > before[i], "{} was not counted", grund.name());
        }
    }
}
