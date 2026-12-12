//! F180 (EBENEN/PRESENT) — welche Ebene der Bildschirm wirklich zeigt.
//!
//! Die Fehlerklasse "der Bildschirm zeigt etwas anderes als die Szene" hat
//! Wochen gekostet (w436 Streifen, w452 52 % schwarz). Dieses Modul beantwortet
//! sie in Zeilen statt in Vermutungen: **eine Zeile je Sonde je 10 Sekunden**,
//! mit einem Praefix, das sagt, wovon sie redet.
//!
//! # Drei Stufen
//!
//! | Stufe | was sie tut | Schalter |
//! |---|---|---|
//! | 1 | zaehlt und liest nur (kein Binden, kein Zeichnen, kein Zustand) | je Sonde einer, Vorgabe **AUS** |
//! | 2 | greift nur, wenn ihr Schalter an ist (Ruecklesung, Pixelvergleich) | je Sonde einer, Vorgabe **AUS** |
//! | 3 | gross und langsam (Listenplan, Composer, Schreibspuren) | je Sonde einer, Vorgabe **AUS** |
//!
//! Jede Sonde ist einzeln abnehmbar: `VICTORY_<NAME>=0` oder nicht gesetzt
//! heisst aus. Im Ruhezustand kostet das Modul **einen** Lesezugriff je
//! Anschlusspunkt: [`wants`] ist ein `OnceLock<u32>`, das einmal aus der
//! Umgebung gefuellt und danach mit einem `Relaxed`-Laden gelesen wird. Ist
//! das Ergebnis 0, kehrt jeder Einstieg sofort um — keine Sprosse, keine
//! Sperre, keine Zeile, keine Allokation.
//!
//! # Praefixe
//!
//! `ebene:` (Ziele/Ebenen), `flip:` (Present/Flip), `szen:` (Szene und
//! Formate), `present:` (die Quelle des Present), `tiefe:` (Tiefe).
//!
//! # Anschlussstellen im Zielbaum
//!
//! * [`targets`] — `draw::State::set_targets` (`draw.rs`), je Bindung
//! * [`shown`] — `queue::show_planes` (`queue.rs`), je praesentiertem Frame
//! * [`our_present`] — `Host::present_planes` (`host.rs`), unser Present
//! * [`refused`] — jeder fruehe Rueckweg in `Host::present_planes`
//! * [`resolved`] — `list::ResolveSubresource` (`list.rs`)
//! * [`cleared`] — `list::ClearRenderTargetView` (`list.rs`)
//! * [`composed`] — `compose::Composer::record` (`compose.rs`)
//!
//! Nur messen: dieses Modul bindet nichts, zeichnet nichts und aendert keinen
//! Zustand. Die Namen, die es nennt, sind **Host-Kopien** (`ID3D12Resource`,
//! wie sie `draw.rs` bindet und `queue.rs` praesentiert), also vergleichbar.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

// ---------------------------------------------------------------------------
// Die Sonden: ein Bit je Sonde, die Stufe als Zahl daneben
// ---------------------------------------------------------------------------

// Stufe 1 — nur lesen.
const RTV: u32 = 1 << 0;
const OMSET: u32 = 1 << 1;
const PRESENT_PROBE: u32 = 1 << 2;
const PRESENT_WRITE: u32 = 1 << 3;
const FINALPLANE: u32 = 1 << 4;
const EBENENBILD: u32 = 1 << 5;
const KOPIE_GRUND: u32 = 1 << 6;
const COMPGATE: u32 = 1 << 7;
const SZENFORMAT: u32 = 1 << 8;
const SCENE_PROBE: u32 = 1 << 9;
const FLIPWHY: u32 = 1 << 10;

// Stufe 2 — greift nur mit ihrem Schalter.
const PRESENT_DROP: u32 = 1 << 11;
const RESOLVESPUR: u32 = 1 << 12;
const SCENEWRITE: u32 = 1 << 13;
const RAW_SCENE: u32 = 1 << 14;
const EBENENWAHR: u32 = 1 << 15;
const EBENENWAHR_GPU: u32 = 1 << 16;
const DECLARATION: u32 = 1 << 17;
const BOUND: u32 = 1 << 18;
const TEXGIFT: u32 = 1 << 19;
const DEPTH_PROBE: u32 = 1 << 20;
const DEPTH_STATE: u32 = 1 << 21;

// Stufe 3 — gross und langsam, nur auf Zuruf.
const PLANEN: u32 = 1 << 22;
const COMPOSE_SPUR: u32 = 1 << 23;
const SZENEWER: u32 = 1 << 24;
const SCHREIBSPUR: u32 = 1 << 25;
const PRESENT_WRITTEN: u32 = 1 << 26;
const PLANES: u32 = 1 << 27;
const IMAGE_TARGETS: u32 = 1 << 28;

/// Die Namen und Stufen der Sonden: `(Bit, Schalter, Name, Stufe)`. Der
/// Schalter steht als ganzes Literal da (`xtask/src/switches.rs` prueft das).
const TABLE: [(u32, &str, &str, u8); 29] = [
    (RTV, "VICTORY_RTV_SPUR", "rtv_spur", 1),
    (OMSET, "VICTORY_OMSET_SPUR", "omset_spur", 1),
    (PRESENT_PROBE, "VICTORY_PRESENT_PROBE", "present_probe", 1),
    (PRESENT_WRITE, "VICTORY_PRESENT_WRITE", "present_write", 1),
    (FINALPLANE, "VICTORY_FINALPLANE", "finalplane", 1),
    (EBENENBILD, "VICTORY_EBENENBILD", "ebenenbild", 1),
    (KOPIE_GRUND, "VICTORY_KOPIE_GRUND", "kopie_grund", 1),
    (COMPGATE, "VICTORY_COMPGATE", "compgate", 1),
    (SZENFORMAT, "VICTORY_SCENE_PER_FORMAT", "szenformat", 1),
    (SCENE_PROBE, "VICTORY_SCENE_PROBE", "scene_probe", 1),
    (FLIPWHY, "VICTORY_FLIPWHY", "flipwhy", 1),
    (PRESENT_DROP, "VICTORY_PRESENT_DROP", "present_drop", 2),
    (RESOLVESPUR, "VICTORY_RESOLVESPUR", "resolvespur", 2),
    (SCENEWRITE, "VICTORY_SCENEWRITE", "scenewrite", 2),
    (RAW_SCENE, "VICTORY_RAW_SCENE", "raw_scene", 2),
    (EBENENWAHR, "VICTORY_EBENEN_WAHR", "ebenenwahr", 2),
    (EBENENWAHR_GPU, "VICTORY_EBENENWAHR_GPU", "ebenenwahr_gpu", 2),
    (DECLARATION, "VICTORY_DECLARATION", "declaration", 2),
    (BOUND, "VICTORY_BOUND", "bound", 2),
    (TEXGIFT, "VICTORY_TEXGIFT", "texgift", 2),
    (DEPTH_PROBE, "VICTORY_DEPTH_PROBE", "depth_probe", 2),
    (DEPTH_STATE, "VICTORY_DEPTH_STATE", "depth_state", 2),
    (PLANEN, "VICTORY_PLANEN", "planen", 3),
    (COMPOSE_SPUR, "VICTORY_COMPOSE_SPUR", "composespur", 3),
    (SZENEWER, "VICTORY_SZENEWER", "szenewer", 3),
    (SCHREIBSPUR, "VICTORY_SCHREIBSPUR", "schreibspur", 3),
    (PRESENT_WRITTEN, "VICTORY_PRESENT_WRITTEN", "present_written", 3),
    (PLANES, "VICTORY_PLANES_PROBE", "planes", 3),
    (IMAGE_TARGETS, "VICTORY_IMAGE_TARGETS", "image_targets", 3),
];

/// Welche Sonden an sind, einmal je Lauf gelesen. **Vorgabe: keine.**
///
/// Im Ruhezustand ist das ein `OnceLock`-Laden und ein Vergleich mit 0 —
/// das ist der ganze Preis (siehe Modul-Doku).
fn wants() -> u32 {
    static WANT: OnceLock<u32> = OnceLock::new();
    *WANT.get_or_init(|| {
        let mut bits = 0u32;
        let mut said = Vec::new();
        for (bit, name, short, stage) in TABLE {
            if crate::switch::on(name) {
                bits |= bit;
                said.push(format!("{short}(Stufe {stage})"));
            }
        }
        if !said.is_empty() {
            eprintln!(
                "ebene: sonden an: {} — je eine Zeile alle 10 s (VICTORY_* abschalten heisst Ruhe)",
                said.join(", ")
            );
        }
        bits
    })
}

/// Ob eine der Sonden in `bits` an ist.
#[inline]
fn has(bits: u32) -> bool {
    wants() & bits != 0
}

/// Ob [`targets`] etwas zu tun hat — der eine Blick, den der Zeichenweg zahlt.
#[inline]
pub(crate) fn targets_wanted() -> bool {
    has(
        RTV | OMSET
            | PRESENT_WRITE
            | FINALPLANE
            | SCENE_PROBE
            | BOUND
            | TEXGIFT
            | SCENEWRITE
            | SCHREIBSPUR
            | DEPTH_PROBE
            | DEPTH_STATE
            | EBENENWAHR
            | EBENENWAHR_GPU
            | TEXGIFT
            | PLANEN
            | IMAGE_TARGETS
            | RAW_SCENE,
    )
}

// ---------------------------------------------------------------------------
// Der 10-Sekunden-Takt: eine Zeile je Sonde, nie mehr
// ---------------------------------------------------------------------------

/// Abstand zweier Zeilen derselben Sonde.
const EVERY_MS: u64 = 10_000;

/// Wann jede Sonde zuletzt sprach (Millisekunden seit dem Start des Laufs).
static SPOKE_AT: [AtomicU64; 29] = [const { AtomicU64::new(0) }; 29];

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Ob die Sonde `bit` jetzt sprechen darf: hoechstens einmal je
/// [`EVERY_MS`], und die erste Zeile erst nach 10 s (ein Lauf, der sofort
/// endet, soll keine halbe Zeile schreiben). Der Tausch ist ein
/// `compare_exchange`, damit zwei Threads nicht dieselbe Zeile schreiben.
fn due(bit: u32) -> bool {
    let slot = bit.trailing_zeros() as usize;
    let last = SPOKE_AT[slot].load(Relaxed);
    let now = now_ms();
    if now < last.saturating_add(EVERY_MS) {
        return false;
    }
    SPOKE_AT[slot]
        .compare_exchange(last, now, Relaxed, Relaxed)
        .is_ok()
}

/// Ein Zeiger als `0x…`, oder `0` fuer "keine".
fn at(v: usize) -> String {
    if v == 0 { "0".to_owned() } else { format!("0x{v:x}") }
}

fn ja_nein(v: bool) -> &'static str {
    if v { "ja" } else { "nein" }
}

// ---------------------------------------------------------------------------
// Was ein Frame zusammentraegt (nur wenn eine Sonde es will)
// ---------------------------------------------------------------------------

/// Die letzten drei gebundenen Ziele (Host-Kopien) und ihre Formate.
static SLOT: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static SLOT_FMT: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// Bindungen (`OMSetRenderTargets`) und gesetzte Ziele dieses Frames.
static BINDS: AtomicU64 = AtomicU64::new(0);
static BOUND_N: AtomicU64 = AtomicU64::new(0);
/// Das Tiefenziel und der Zustand, den es braucht.
static DEPTH_NOW: AtomicUsize = AtomicUsize::new(0);
static DEPTH_STATE_NOW: AtomicU32 = AtomicU32::new(0);
/// Welche Tiefenzustaende der Frame gesehen hat (Bit je Zustand).
static DEPTH_STATES: AtomicU32 = AtomicU32::new(0);
/// `ResolveSubresource` und `ClearRenderTargetView` seit der letzten Zeile.
static RESOLVES: AtomicU64 = AtomicU64::new(0);
static RESOLVE_FMT: AtomicU32 = AtomicU32::new(0);
static CLEARS: AtomicU64 = AtomicU64::new(0);
static CLEAR_TEX: AtomicUsize = AtomicUsize::new(0);
/// Composer-Zeichnungen seit der letzten Zeile.
static COMPOSER_DRAWS: AtomicU64 = AtomicU64::new(0);
/// Der Formathash des Swap-Chains-Ziels und die Zahl der Ebenen, die unser
/// Present zuletzt genommen hat.
static SWAP_FMT: AtomicU32 = AtomicU32::new(0);
/// Warum unser Present nicht gezeigt hat (je Grund ein Zaehler).
static WHY_FORMAT: AtomicU64 = AtomicU64::new(0);
static WHY_SWAP: AtomicU64 = AtomicU64::new(0);
static WHY_COMPOSER: AtomicU64 = AtomicU64::new(0);
static WHY_DETACHED: AtomicU64 = AtomicU64::new(0);
static WHY_RESIZE: AtomicU64 = AtomicU64::new(0);
/// Was unser Present getan hat: gezeigt, verdeckt, Fehler, weitergereicht,
/// ueber die iGPU.
static OUR_OK: AtomicU64 = AtomicU64::new(0);
static OUR_OCCLUDED: AtomicU64 = AtomicU64::new(0);
static OUR_FAILED: AtomicU64 = AtomicU64::new(0);
static OUR_HANDED: AtomicU64 = AtomicU64::new(0);
static OUR_IGPU: AtomicU64 = AtomicU64::new(0);
static OUR_DROPPED: AtomicU64 = AtomicU64::new(0);
static OUR_TOTAL: AtomicU64 = AtomicU64::new(0);
/// Die Draws, die die letzte Zeile gezaehlt hat (fuer den Unterschied je Frame).
static DRAWN_AT: AtomicU64 = AtomicU64::new(0);
/// Ob der Praesentierer zwei Ebenen zusammensetzt.
static COMPOSED: AtomicU64 = AtomicU64::new(0);
static TWO_PLANES: AtomicU64 = AtomicU64::new(0);

/// Die Probe-Pixel der praesentierten Ebene (Mittel, Hoechstwert), von
/// `host.rs` aus `capture::probe` gesetzt — `u32::MAX` heisst: keine gelesen.
#[cfg(feature = "diagnostics")]
static LAST_PROBE: AtomicU32 = AtomicU32::new(u32::MAX);

/// Ob eine Sonde die Probe-Pixel braucht (dann liest `host.rs` sie).
#[cfg(feature = "diagnostics")]
#[inline]
pub(crate) fn probe_wanted() -> bool {
    has(PRESENT_PROBE | EBENENWAHR)
}

/// `host.rs` hat die Probe-Pixel der praesentierten Ebene gelesen.
#[cfg(feature = "diagnostics")]
pub(crate) fn probe_pixels(mean: u8, max: u8) {
    if !probe_wanted() {
        return;
    }
    LAST_PROBE.store(u32::from(mean) << 8 | u32::from(max), Relaxed);
}

#[cfg(feature = "diagnostics")]
fn last_probe() -> Option<(u8, u8)> {
    let v = LAST_PROBE.load(Relaxed);
    (v != u32::MAX).then(|| ((v >> 8) as u8, v as u8))
}

/// `draw::State::set_targets`: `hosts` sind die Host-Kopien der Ziele (0 =
/// keins), `fmts` ihre Formate.
///
/// Nur zaehlen und merken; nichts hiervon bindet oder zeichnet.
pub(crate) fn targets(hosts: &[usize], fmts: &[u32], depth: usize, depth_state: u32) {
    let want = wants();
    if want == 0 {
        return;
    }
    BINDS.fetch_add(1, Relaxed);
    BOUND_N.fetch_add(hosts.len() as u64, Relaxed);
    for (slot, &h) in hosts.iter().take(3).enumerate() {
        SLOT[slot].store(h, Relaxed);
        SLOT_FMT[slot].store(fmts.get(slot).copied().unwrap_or(0), Relaxed);
    }
    DEPTH_NOW.store(depth, Relaxed);
    DEPTH_STATE_NOW.store(depth_state, Relaxed);
    if want & (DEPTH_STATE | DEPTH_PROBE) != 0 {
        let bit = 1u32 << (depth_state & 0x1f).min(31);
        DEPTH_STATES.fetch_or(bit, Relaxed);
    }
}

/// `list::ResolveSubresource`: eine Aufloesung lief, mit `format`.
pub(crate) fn resolved(format: u32) {
    if !has(RESOLVESPUR) {
        return;
    }
    RESOLVES.fetch_add(1, Relaxed);
    RESOLVE_FMT.store(format, Relaxed);
}

/// `list::ClearRenderTargetView`: ein Ziel wurde geleert.
pub(crate) fn cleared(texture: usize) {
    if !has(IMAGE_TARGETS) {
        return;
    }
    CLEARS.fetch_add(1, Relaxed);
    CLEAR_TEX.store(texture, Relaxed);
}

/// `compose::Composer::record`: der Composer zeichnete.
pub(crate) fn composed() {
    if !has(COMPOSE_SPUR) {
        return;
    }
    COMPOSER_DRAWS.fetch_add(1, Relaxed);
}

/// Das Format, in das unser Present schreibt (fuer `szenformat`).
pub(crate) fn swap_format(format: u32) {
    if !has(SZENFORMAT) {
        return;
    }
    SWAP_FMT.store(format, Relaxed);
}

/// Ein Grund, aus dem `Host::present_planes` nichts zeigt.
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(crate) enum Warum {
    Format,
    SwapChain,
    Composer,
    Detached,
    Resize,
}

/// `Host::present_planes` kehrt(e) ohne Bild zurueck: `why` ist der Grund.
pub(crate) fn refused(why: Warum) {
    if !has(KOPIE_GRUND) {
        return;
    }
    match why {
        Warum::Format => WHY_FORMAT.fetch_add(1, Relaxed),
        Warum::SwapChain => WHY_SWAP.fetch_add(1, Relaxed),
        Warum::Composer => WHY_COMPOSER.fetch_add(1, Relaxed),
        Warum::Detached => WHY_DETACHED.fetch_add(1, Relaxed),
        Warum::Resize => WHY_RESIZE.fetch_add(1, Relaxed),
    };
}

/// Das Ergebnis unseres eigenen Present (`Host::present_planes`): `status` ist
/// das `HRESULT` der Swap-Chain, `handed` sagt, ob der Sender es machte,
/// `igpu`, ob die iGPU-Anzeige es zeigt, `shown`, ob der Zaehler es annahm.
pub(crate) fn our_present(frame: u64, status: i32, handed: bool, igpu: bool, shown: bool) {
    let want = wants();
    if want & (FLIPWHY | PRESENT_DROP) == 0 {
        return;
    }
    OUR_TOTAL.fetch_add(1, Relaxed);
    if handed {
        OUR_HANDED.fetch_add(1, Relaxed);
    }
    if igpu {
        OUR_IGPU.fetch_add(1, Relaxed);
    }
    match status {
        0 => {
            OUR_OK.fetch_add(1, Relaxed);
        }
        // DXGI_STATUS_OCCLUDED: das Fenster ist verdeckt, kein Fehler.
        0x087A_0001 => {
            OUR_OCCLUDED.fetch_add(1, Relaxed);
        }
        s if s < 0 => {
            OUR_FAILED.fetch_add(1, Relaxed);
        }
        _ => {}
    }
    if !shown {
        OUR_DROPPED.fetch_add(1, Relaxed);
    }
    if want & FLIPWHY != 0 && due(FLIPWHY) {
        eprintln!(
            "flip: flipwhy f={frame} status={status:#x} ok={} verdeckt={} fehler={} gehandelt={} \
             igpu={} gesamt={}",
            OUR_OK.load(Relaxed),
            OUR_OCCLUDED.load(Relaxed),
            OUR_FAILED.load(Relaxed),
            OUR_HANDED.load(Relaxed),
            OUR_IGPU.load(Relaxed),
            OUR_TOTAL.load(Relaxed)
        );
    }
    if want & PRESENT_DROP != 0 && due(PRESENT_DROP) {
        let dropped = OUR_DROPPED.load(Relaxed);
        let total = OUR_TOTAL.load(Relaxed).max(1);
        eprintln!(
            "flip: present_drop f={frame} nicht_gezeigt={dropped} von={total} ({:.1} %) status={status:#x}",
            dropped as f64 * 100.0 / total as f64
        );
        OUR_DROPPED.store(0, Relaxed);
        OUR_TOTAL.store(0, Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Der Present: was der Frame zusammentrug, wird hier zu Zeilen
// ---------------------------------------------------------------------------

/// Was der Frame seit der letzten Zeile zusammentrug.
struct Gathered {
    slots: [usize; 3],
    slot_fmt: [u32; 3],
    binds: u64,
    bound_n: u64,
    depth: usize,
    depth_state: u32,
    depth_states: u32,
    resolves: u64,
    resolve_fmt: u32,
    clears: u64,
    clear_tex: usize,
    composer_draws: u64,
}

fn gather() -> Gathered {
    Gathered {
        slots: [SLOT[0].load(Relaxed), SLOT[1].load(Relaxed), SLOT[2].load(Relaxed)],
        slot_fmt: [SLOT_FMT[0].load(Relaxed), SLOT_FMT[1].load(Relaxed), SLOT_FMT[2].load(Relaxed)],
        binds: BINDS.swap(0, Relaxed),
        bound_n: BOUND_N.swap(0, Relaxed),
        depth: DEPTH_NOW.load(Relaxed),
        depth_state: DEPTH_STATE_NOW.load(Relaxed),
        depth_states: DEPTH_STATES.swap(0, Relaxed),
        resolves: RESOLVES.swap(0, Relaxed),
        resolve_fmt: RESOLVE_FMT.load(Relaxed),
        clears: CLEARS.swap(0, Relaxed),
        clear_tex: CLEAR_TEX.load(Relaxed),
        composer_draws: COMPOSER_DRAWS.swap(0, Relaxed),
    }
}

/// Die Beschreibung einer Host-Kopie, wie sie der Titel sie anlegte.
fn desc_of(texture: &ID3D12Resource) -> (u32, u32, u32, u32, u32, u32) {
    // SAFETY: eine lebende Ressource; eine reine Abfrage.
    let d = unsafe { texture.GetDesc() };
    (
        d.Format.0 as u32,
        d.Width as u32,
        d.Height,
        d.Flags.0 as u32,
        u32::from(d.MipLevels),
        u32::from(d.DepthOrArraySize),
    )
}

fn raw_of(texture: &ID3D12Resource) -> usize {
    use windows::core::Interface as _;
    texture.as_raw() as usize
}

/// `queue::show_planes`: der Titel praesentiert `basis` (seine Host-Kopie) und
/// vielleicht eine zweite Ebene `overlay`. `titel` ist der Zeiger, den der
/// Titel selbst praesentiert.
///
/// Hier endet der Frame: was `targets` und die Zaehler seit dem letzten
/// Present gesammelt haben, wird zu hoechstens einer Zeile je Sonde.
#[allow(clippy::too_many_lines)]
pub(crate) fn shown(
    frame: u64,
    titel: usize,
    basis: &ID3D12Resource,
    overlay: Option<&ID3D12Resource>,
) {
    let want = wants();
    if want == 0 {
        return;
    }
    // SAFETY: lebende Ressourcen; reine Abfragen.
    let (bfmt, bw, bh, bflags, bmips, barray) = desc_of(basis);
    let over = overlay.map(desc_of);
    let basis_host = raw_of(basis);
    let over_host = overlay.map(raw_of);
    let g = gather();
    let drawn = crate::draw::drawn();
    let per_frame = drawn.saturating_sub(DRAWN_AT.swap(drawn, Relaxed));
    let in_targets = basis_host != 0 && g.slots.iter().any(|&s| s == basis_host);
    if overlay.is_some() {
        TWO_PLANES.fetch_add(1, Relaxed);
    }

    // ---- Stufe 1 -----------------------------------------------------------
    if want & RTV != 0 && due(RTV) {
        eprintln!(
            "ebene: rtv_spur f={frame} bindungen={} ziele={} rt0={} rt1={} rt2={} tiefe={} draws={per_frame}",
            g.binds,
            g.bound_n,
            at(g.slots[0]),
            at(g.slots[1]),
            at(g.slots[2]),
            at(g.depth)
        );
    }
    if want & OMSET != 0 && due(OMSET) {
        let per_bind = if g.binds == 0 { 0.0 } else { g.bound_n as f64 / g.binds as f64 };
        eprintln!(
            "ebene: omset_spur f={frame} bindungen={} ziele={} je_bindung={per_bind:.2} draws={per_frame}",
            g.binds, g.bound_n
        );
    }
    if want & FINALPLANE != 0 && due(FINALPLANE) {
        eprintln!(
            "ebene: finalplane f={frame} letztes_ziel={} praesentiert={} gleich={} draws={per_frame}",
            at(g.slots[0]),
            at(basis_host),
            ja_nein(g.slots[0] == basis_host)
        );
    }
    if want & EBENENBILD != 0 && due(EBENENBILD) {
        let o = match over {
            Some((fmt, w, h, ..)) => format!("0x{fmt:x} {w}x{h}"),
            None => "keine".to_owned(),
        };
        eprintln!(
            "ebene: ebenenbild f={frame} ebenen={} basis=0x{bfmt:x} {bw}x{bh} overlay={o}",
            if overlay.is_some() { 2 } else { 1 }
        );
    }
    if want & COMPGATE != 0 && due(COMPGATE) {
        let comp = COMPOSED.load(Relaxed);
        let two = TWO_PLANES.load(Relaxed);
        eprintln!(
            "ebene: compgate f={frame} zweiebenen={} zusammengesetzt={comp} ohne_composer={} \
             gesamt={}",
            two,
            two.saturating_sub(comp),
            frame
        );
    }
    if want & SZENFORMAT != 0 && due(SZENFORMAT) {
        let swap = SWAP_FMT.load(Relaxed);
        let o = over.map_or_else(|| "keine".to_owned(), |(fmt, ..)| format!("0x{fmt:x}"));
        eprintln!(
            "szen: szenformat f={frame} basis=0x{bfmt:x} overlay={o} swap=0x{swap:x} ebenen={} \
             basis_flags=0x{bflags:x}",
            if overlay.is_some() { 2 } else { 1 }
        );
    }
    if want & SCENE_PROBE != 0 && due(SCENE_PROBE) {
        eprintln!(
            "szen: scene_probe f={frame} szene={} praesentiert={} treffer={} draws={per_frame} \
             ziele={}",
            at(g.slots[0]),
            at(basis_host),
            ja_nein(in_targets),
            g.bound_n
        );
    }
    if want & PRESENT_WRITE != 0 && due(PRESENT_WRITE) {
        eprintln!(
            "present: present_write f={frame} quelle={} geschrieben={} ziel={} bindungen={}",
            at(basis_host),
            ja_nein(in_targets),
            at(g.slots[0]),
            g.binds
        );
    }
    if want & KOPIE_GRUND != 0 && due(KOPIE_GRUND) {
        eprintln!(
            "present: kopie_grund f={frame} format={} swapchain={} composer={} abgehaengt={} \
             resize={}",
            WHY_FORMAT.load(Relaxed),
            WHY_SWAP.load(Relaxed),
            WHY_COMPOSER.load(Relaxed),
            WHY_DETACHED.load(Relaxed),
            WHY_RESIZE.load(Relaxed)
        );
        for c in [&WHY_FORMAT, &WHY_SWAP, &WHY_COMPOSER, &WHY_DETACHED, &WHY_RESIZE] {
            c.store(0, Relaxed);
        }
    }

    // ---- Stufe 2 (jede nur mit ihrem Schalter) -----------------------------
    if want & RAW_SCENE != 0 && due(RAW_SCENE) {
        eprintln!(
            "szen: raw_scene f={frame} titel={} host={} kopie_vorhanden={} gleich={}",
            at(titel),
            at(basis_host),
            ja_nein(basis_host != 0),
            ja_nein(titel != 0 && titel == basis_host)
        );
    }
    if want & DECLARATION != 0 && due(DECLARATION) {
        eprintln!(
            "szen: declaration f={frame} fmt=0x{bfmt:x} {bw}x{bh} flags=0x{bflags:x} mips={bmips} \
             array={barray} ebenen={}",
            if overlay.is_some() { 2 } else { 1 }
        );
    }
    if want & TEXGIFT != 0 && due(TEXGIFT) {
        let o = over_host.map_or_else(|| "keine".to_owned(), at);
        eprintln!(
            "szen: texgift f={frame} basis={} overlay={o} rt0={} rt1={} titel={}",
            at(basis_host),
            at(g.slots[0]),
            at(g.slots[1]),
            at(titel)
        );
    }
    if want & BOUND != 0 && due(BOUND) {
        eprintln!(
            "ebene: bound f={frame} ziele={} rt0={} tiefe={} tiefenzustand={:#x} in_zielen={}",
            g.bound_n,
            at(g.slots[0]),
            at(g.depth),
            g.depth_state,
            ja_nein(in_targets)
        );
    }
    if want & SCENEWRITE != 0 && due(SCENEWRITE) {
        eprintln!(
            "szen: scenewrite f={frame} bindungen={} ziele={} draws={per_frame} szene_gebunden={}",
            g.binds,
            g.bound_n,
            ja_nein(in_targets)
        );
    }
    if want & DEPTH_PROBE != 0 && due(DEPTH_PROBE) {
        eprintln!(
            "tiefe: depth_probe f={frame} tiefe={} zustand={:#x} bindungen={} \
             tiefe_gebunden={}",
            at(g.depth),
            g.depth_state,
            g.binds,
            ja_nein(g.depth != 0)
        );
    }
    if want & DEPTH_STATE != 0 && due(DEPTH_STATE) {
        eprintln!(
            "tiefe: depth_state f={frame} zustand={:#x} gesehen=0x{:x} tiefe={}",
            g.depth_state, g.depth_states, at(g.depth)
        );
    }
    if want & RESOLVESPUR != 0 && due(RESOLVESPUR) {
        eprintln!(
            "ebene: resolvespur f={frame} resolves={} fmt=0x{:x} draws={per_frame}",
            g.resolves, g.resolve_fmt
        );
    }
    sagen_ebenenwahr(frame, in_targets, per_frame);
    if want & EBENENWAHR_GPU != 0 {
        ebenenwahr_gpu(frame, None);
    }

    // ---- Stufe 3 (gross und langsam, nur auf Zuruf) -------------------------
    if want & PLANEN != 0 && due(PLANEN) {
        eprintln!(
            "ebene: planen f={frame} bindungen={} ziele={} draws={per_frame} resolves={} \
             clears={}",
            g.binds, g.bound_n, g.resolves, g.clears
        );
    }
    if want & COMPOSE_SPUR != 0 && due(COMPOSE_SPUR) {
        eprintln!(
            "ebene: composespur f={frame} composer_draws={} ebenen={}",
            g.composer_draws,
            if overlay.is_some() { 2 } else { 1 }
        );
    }
    if want & SZENEWER != 0 && due(SZENEWER) {
        eprintln!(
            "szen: szenewer f={frame} schreib_bindungen={} ziele={} resolves={} clears={} \
             szene_gebunden={}",
            g.binds,
            g.bound_n,
            g.resolves,
            g.clears,
            ja_nein(in_targets)
        );
    }
    if want & SCHREIBSPUR != 0 && due(SCHREIBSPUR) {
        eprintln!(
            "szen: schreibspur f={frame} bindungen={} ziele={} rt0={} rt0_fmt=0x{:x}",
            g.binds,
            g.bound_n,
            at(g.slots[0]),
            g.slot_fmt[0]
        );
    }
    if want & PRESENT_WRITTEN != 0 && due(PRESENT_WRITTEN) {
        eprintln!(
            "present: present_written f={frame} quelle={} in_zielen={} bindungen={} draws={per_frame}",
            at(basis_host),
            ja_nein(in_targets),
            g.binds
        );
    }
    if want & PLANES != 0 && due(PLANES) {
        let o = match over {
            Some((fmt, w, h, ..)) => format!("0x{fmt:x} {w}x{h}"),
            None => "keine".to_owned(),
        };
        eprintln!(
            "ebene: planes f={frame} ebenen={} basis=0x{bfmt:x} {bw}x{bh} overlay={o} swap=0x{:x}",
            if overlay.is_some() { 2 } else { 1 },
            SWAP_FMT.load(Relaxed)
        );
    }
    if want & IMAGE_TARGETS != 0 && due(IMAGE_TARGETS) {
        eprintln!(
            "szen: image_targets f={frame} clears={} letzte_textur={} ziele={}",
            g.clears,
            at(g.clear_tex),
            g.bound_n
        );
    }

    // Der Frame ist vorbei: die Slots gelten fuer den naechsten.
    if want & (RTV | FINALPLANE | BOUND | TEXGIFT | SCENE_PROBE | PRESENT_WRITE | SCHREIBSPUR) != 0 {
        for slot in &SLOT {
            slot.store(0, Relaxed);
        }
    }
}

/// `compose::Composer` hat zwei Ebenen zusammengesetzt: der Zaehler fuer
/// `compgate`.
pub(crate) fn was_composed() {
    if !has(COMPGATE | COMPOSE_SPUR) {
        return;
    }
    COMPOSED.fetch_add(1, Relaxed);
}

// ---------------------------------------------------------------------------
// Stufe 2 mit Ruecklesung (nur in diagnostics-Bauten)
// ---------------------------------------------------------------------------

/// `present_probe`: Mittel und Hoechstwert der Probe-Pixel, die unser Present
/// aus der praesentierten Ebene liest (`capture::probe`).
#[cfg(feature = "diagnostics")]
pub(crate) fn present_probe(frame: u64, fmt: u32, w: u32, h: u32, mean: u8, max: u8) {
    if !has(PRESENT_PROBE) || !due(PRESENT_PROBE) {
        return;
    }
    eprintln!(
        "present: present_probe f={frame} fmt=0x{fmt:x} {w}x{h} mittel={mean} max={max} \
         schwarz={}",
        ja_nein(max < 8)
    );
}

/// `ebenenwahr`: der Bildschirm zeigt die Szene — Beleg ohne Pixelvergleich:
/// die praesentierte Ebene ist **die** zuletzt gebundene (Host-Kopie), Draws
/// liefen in sie, und ihre Probe-Pixel sind nicht schwarz. Der echte
/// Pixelvergleich Basis↔Szene braeuchte eine zweite Ruecklesung mit
/// Zustandswechsel der Szene; das waere Verhalten im Ruhezustand und ist
/// deshalb **nicht** gebaut (siehe ABNAHME).
#[cfg(feature = "diagnostics")]
fn sagen_ebenenwahr(frame: u64, in_targets: bool, draws: u64) {
    if !has(EBENENWAHR) || !due(EBENENWAHR) {
        return;
    }
    let probe = last_probe();
    eprintln!(
        "ebene: ebenenwahr f={frame} in_zielen={} draws={draws} mittel={} max={} \
         nicht_schwarz={} gleich={}",
        ja_nein(in_targets),
        probe.map_or(-1, |(m, _)| i32::from(m)),
        probe.map_or(-1, |(_, x)| i32::from(x)),
        ja_nein(probe.is_some_and(|(_, max)| max >= 8)),
        ja_nein(in_targets && probe.is_some_and(|(_, max)| max >= 8))
    );
}

#[cfg(not(feature = "diagnostics"))]
fn sagen_ebenenwahr(frame: u64, in_targets: bool, draws: u64) {
    if !has(EBENENWAHR) || !due(EBENENWAHR) {
        return;
    }
    eprintln!(
        "ebene: ebenenwahr f={frame} in_zielen={} draws={draws} probe=nicht_lesbar (Bau ohne diagnostics)",
        ja_nein(in_targets)
    );
}

/// `ebenenwahr_gpu`: die Zahl der nicht voll deckenden Proben einer
/// Alpha-Abfrage im Composer-Durchgang. **Nicht gebaut**: die Abfrage
/// braeuchte einen eigenen Vollbild-Durchgang im Composer, und die Kopfregeln
/// verbieten den Umbau des Composers fuer eine Sonde. Die Sonde sagt das,
/// statt eine Zahl zu erfinden.
pub(crate) fn ebenenwahr_gpu(frame: u64, nonopaque: Option<u64>) {
    if !has(EBENENWAHR_GPU) || !due(EBENENWAHR_GPU) {
        return;
    }
    match nonopaque {
        Some(n) => eprintln!(
            "ebene: ebenenwahr_gpu f={frame} nicht_opak={n} deckend={}",
            ja_nein(n == 0)
        ),
        None => eprintln!(
            "ebene: ebenenwahr_gpu f={frame} gilt_als_gleich=nicht_gemessen \
             (Alpha-Abfrage nicht gebaut; siehe temp/review/RX580-N6-ABNAHME.md)"
        ),
    }
}

#[cfg(all(test, feature = "diagnostics"))]
mod tests {
    use super::*;

    /// Ohne Schalter ist keine Sonde an, und der Zeichenweg zahlt einen Blick.
    #[test]
    fn every_probe_is_off_without_its_switch() {
        for (_, name, short, _) in TABLE {
            if std::env::var(name).is_ok() {
                eprintln!("skipping: {short} ({name}) is set in this shell");
                return;
            }
        }
        assert_eq!(wants(), 0, "ohne Schalter darf keine Sonde an sein");
        assert!(!targets_wanted());
    }

    /// Der Takt: die erste Zeile kommt nicht vor 10 s, und nicht zweimal.
    #[test]
    fn the_tick_speaks_at_most_once_every_ten_seconds() {
        // Der Lauf ist juenger als 10 s: nichts darf sprechen.
        assert!(!due(FLIPWHY) || now_ms() >= EVERY_MS);
        let first = due(FLIPWHY);
        if first {
            assert!(!due(FLIPWHY), "zweimal im selben Takt");
        }
    }

    #[test]
    fn pointers_and_yes_no_read_as_the_lines_need() {
        assert_eq!(at(0), "0");
        assert_eq!(at(0x1c), "0x1c");
        assert_eq!(ja_nein(true), "ja");
        assert_eq!(ja_nein(false), "nein");
    }
}

