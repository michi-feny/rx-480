//! Bildmessung je Present (N5): mittel / schwarz / weiss / rosa / d1d3, eine
//! Zeile je 10 s (`VICTORY_IMAGE_CENSUS=1`, Vorgabe **AUS**).
//!
//! ```text
//! bild: mittel=<0..1> schwarz=<%> weiss=<%> rosa=<%> d1d3=<x.xx> karte_abgelehnt=<n> puffer_ohne_kopie=<n> n=<frames>
//! ```
//!
//! * `mittel`  - mittlere Helligkeit der gemessenen Pixel, 0..1.
//! * `schwarz` - Anteil der Pixel mit Helligkeit < 0,05 (Prozent).
//! * `weiss`   - Anteil der Pixel mit Helligkeit > 0,95 (Prozent).
//! * `rosa`    - Anteil der rosa/magentafarbenen Pixel (Prozent): Rot und
//!   Blau deutlich ueber Gruen (siehe [`crate::image_stats`]).
//! * `d1d3`    - Streifenmass: mittlere Differenz benachbarter Spaltenmittel
//!   geteilt durch dieselbe im Abstand von drei Spalten. Ohne Streifen unter
//!   1, mit einem senkrechten 3er-Muster darueber.
//! * `karte_abgelehnt` - Titel-Puffer, denen die Karte keine Kopie gab
//!   (`VICTORY_CARD_ROOM_FOR_BUFFERS=0`: 80 % statt 97 % der Budgetlinie),
//!   seit dem Start gezaehlt; solche Puffer werden als **Nullen** gelesen
//!   (`shadow.rs` an der Stelle der Zeile "no card copy for a title buffer").
//! * `puffer_ohne_kopie` - wie viele dieser Titel-Puffer **jetzt** noch leben
//!   und keine Kartenkopie haben.
//! * `n`       - wie viele Frames in dieses Fenster gemessen wurden.
//!
//! **Woher die Pixel kommen** - kein zweiter Rueckleseweg neben dem, der
//! schon laeuft:
//!
//! 1. Laeuft `crate::capture::read_back` fuer diesen Frame ohnehin (ein
//!    gespeicherter oder gelisteter Frame), rechnet [`read_full`] auf dem
//!    fertigen Ruecklesepuffer. Keine zusaetzliche Kopie.
//! 2. Sonst legt [`take`] 36 **ganze Zeilen** der Quelle in einen eigenen
//!    kleinen Ruecklesepuffer (36 Kopien, rund 0,55 MB bei 3840 px) in die
//!    Liste, die fuer diesen Present ohnehin laeuft - kein zweites Kommando,
//!    keine zweite Warteschlange.
//!
//! Gemessen wird (Vorgabe) jedes vierte Present, das erste immer; mit
//! `VICTORY_IMAGE_CENSUS_ALL=1` jedes. Ohne die Schalter kostet diese Datei
//! einen `OnceLock`-Blick je Present und sonst nichts.
//!
//! Gelesen wird nach der Praesentationskopie und vor der Diagnose-Leiste -
//! die Zahlen beschreiben also das Bild, das auf den Schirm geht, ohne HUD.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, mpsc};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::image_stats::{Numbers, ROWS, numbers, row_of};

/// `VICTORY_IMAGE_CENSUS=1` (Vorgabe AUS).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_IMAGE_CENSUS");
        if on {
            eprintln!("hier bin ich: BILDMESSUNG an zeilen={ROWS} zeile_je=10s schalter=VICTORY_IMAGE_CENSUS");
        }
        on
    })
}

/// `VICTORY_IMAGE_CENSUS_ALL=1`: jedes Present messen statt jedes vierte.
fn every() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_IMAGE_CENSUS_ALL"))
}

/// Ein Ruecklesepuffer der Bildmessung.
pub(crate) struct Taken {
    buffer: ID3D12Resource,
    /// Bytes je Zeile in `buffer` (Vielfaches von 256, D3D12 verlangt das).
    pitch: u32,
    width: u32,
    bgra: bool,
}

/// Puffer, die nicht unterwegs sind.
static FREE: Mutex<Vec<Taken>> = Mutex::new(Vec::new());
/// Frames, deren Ruecklesung noch laeuft (hoechstens 8 gleichzeitig).
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Wie viele Present-Frames diese Sonde gesehen hat (fuer die Auswahl).
static SEEN: AtomicU64 = AtomicU64::new(0);

/// Der Rahmen um `width * 4` Bytes: D3D12 verlangt ein Vielfaches von 256.
fn pitch_of(width: u32) -> u32 {
    (width.max(1) * 4).next_multiple_of(256)
}

/// Ist dieses Format eines, das [`crate::image_stats::numbers`] lesen kann?
fn readable(format: DXGI_FORMAT) -> Option<bool> {
    match format.0 {
        27 | 28 | 29 => Some(false),       // R8G8B8A8 (TYPELESS/UNORM/UNORM_SRGB)
        87 | 90 | 91 => Some(true),       // B8G8R8A8 (UNORM/TYPELESS/UNORM_SRGB)
        _ => None,
    }
}

/// Die 36 Zeilen von `source` in einen Ruecklesepuffer kopieren, in die
/// **laufende** Liste dieses Presents.
///
/// `source` steht davor in `COPY_SOURCE` und danach wieder so (bei der
/// Rueckwand macht `swap` die Uebergaenge, hier wird nichts umgestellt).
pub(crate) fn take(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    source: &ID3D12Resource,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
) -> Option<Taken> {
    if !on() || WAITING.load(Relaxed) > 8 {
        return None;
    }
    let n = SEEN.fetch_add(1, Relaxed) + 1;
    if !every() && n != 1 && !n.is_multiple_of(4) {
        return None;
    }
    let bgra = readable(format)?;
    let pitch = pitch_of(width);
    let bytes = u64::from(pitch) * ROWS as u64;
    let taken = match FREE.lock().unwrap_or_else(|e| e.into_inner()).pop() {
        Some(t) if t.pitch == pitch && t.width == width && t.bgra == bgra => t,
        Some(alt) => {
            // Andere Groesse: der alte Puffer wird nicht mehr gebraucht.
            drop(alt);
            fresh(device, pitch, width, bytes, bgra)?
        }
        None => fresh(device, pitch, width, bytes, bgra)?,
    };
    let src = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(source) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: an open list, live resources; one region per sampled row.
    unsafe {
        for r in 0..ROWS {
            let y = row_of(r, height);
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&taken.buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::from(pitch) * r as u64,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: width,
                            Height: 1,
                            Depth: 1,
                            RowPitch: pitch,
                        },
                    },
                },
            };
            let region = D3D12_BOX {
                left: 0,
                top: y,
                front: 0,
                right: width,
                bottom: y + 1,
                back: 1,
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &src, Some(&region));
        }
    }
    Some(taken)
}

fn fresh(device: &ID3D12Device, pitch: u32, width: u32, bytes: u64, bgra: bool) -> Option<Taken> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_READBACK,
        ..Default::default()
    };
    let mut buffer: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a small read-back buffer.
    unsafe {
        device
            .CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
            .ok()?;
    }
    Some(Taken {
        buffer: buffer?,
        pitch,
        width,
        bgra,
    })
}

/// Ein fertiges Bild messen: `buffer` haelt 36 Zeilen (`taken`) oder das
/// ganze Bild (`rows_of` gibt die zu lesenden Zeilen).
fn measure(buffer: &ID3D12Resource, pitch: u32, width: u32, bgra: bool, rows: &[usize]) {
    let mut data = std::ptr::null_mut();
    let len = u64::from(pitch) * rows.iter().max().map_or(1, |r| r + 1) as u64;
    // SAFETY: the copy has run (the caller waited on its submission); the
    // mapping spans the rows read below.
    unsafe {
        if buffer.Map(0, Some(&D3D12_RANGE { Begin: 0, End: len as usize }), Some(&mut data)).is_err()
            || data.is_null()
        {
            return;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len as usize);
        let stats = numbers(bytes, width as usize, pitch as usize, bgra, rows);
        buffer.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        add(stats);
    }
}

/// Die Liste mit diesem Puffer lief als Submission `flown` (0: sie lief
/// schon). Gemessen wird in einem eigenen Faden, nie im Present-Weg.
pub(crate) fn sent(taken: Taken, flown: u64) {
    static THREAD: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    let Some(to) = THREAD.get_or_init(|| {
        let (to, from) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("victory image census".into())
            .spawn(move || work(&from))
            .ok()
            .map(|_| to)
    }) else {
        return;
    };
    WAITING.fetch_add(1, Relaxed);
    let _ = to.send(Job { taken, flown });
}

struct Job {
    taken: Taken,
    flown: u64,
}

fn work(from: &mpsc::Receiver<Job>) {
    while let Ok(job) = from.recv() {
        let start = std::time::Instant::now();
        while crate::host::submissions().1 < job.flown {
            if start.elapsed() > std::time::Duration::from_secs(5) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let rows: Vec<usize> = (0..ROWS).collect();
        measure(
            &job.taken.buffer,
            job.taken.pitch,
            job.taken.width,
            job.taken.bgra,
            &rows,
        );
        WAITING.fetch_sub(1, Relaxed);
        FREE.lock().unwrap_or_else(|e| e.into_inner()).push(job.taken);
    }
}

/// Ein Frame, der ohnehin zurueckgelesen wurde (gespeicherte oder gelistete
/// Frames): dieselben Zahlen ohne eine zweite Kopie. Jede 16. Zeile.
///
/// Gerufen wird sie im Diagnose-Bau (`capture` gibt es nur dort); ohne das
/// Feature gibt es keinen zweiten Rueckleseweg.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn read_full(buffer: &ID3D12Resource, footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT) {
    if !on() {
        return;
    }
    let f = footprint.Footprint;
    let Some(bgra) = readable(f.Format) else {
        return;
    };
    let height = f.Height.max(1);
    let mut rows = Vec::with_capacity((height / 16 + 1) as usize);
    let mut y = 0;
    while y < height {
        rows.push(footprint.Offset as usize / f.RowPitch as usize + y as usize);
        y += 16.max(1);
    }
    measure(buffer, f.RowPitch, f.Width, bgra, &rows);
}

// --- das Fenster: eine Zeile je 10 s -------------------------------------

/// Ein Messfenster sammelt, was in 10 s an Bildern hereinkommt.
#[derive(Default)]
struct Window {
    mittel: f64,
    schwarz: f64,
    weiss: f64,
    rosa: f64,
    d1d3: f64,
    n: u64,
    /// Wann die letzte Zeile geschrieben wurde (ms seit dem ersten Bild).
    letzte: Option<u64>,
}

static WINDOW: Mutex<Option<Window>> = Mutex::new(None);

fn now_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Ein gemessenes Bild ins Fenster; alle 10 s eine Zeile.
fn add(s: Numbers) {
    if s.pixels == 0 {
        return;
    }
    let mut guard = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let w = guard.get_or_insert_with(|| Window {
        letzte: Some(now_ms()),
        ..Default::default()
    });
    w.mittel += s.mean;
    w.schwarz += s.black;
    w.weiss += s.white;
    w.rosa += s.rosa;
    w.d1d3 += s.d1d3.min(99.0);
    w.n += 1;
    let now = now_ms();
    let due = w.letzte.is_none_or(|last| now.saturating_sub(last) >= 10_000);
    if !due || w.n == 0 {
        return;
    }
    let n = w.n as f64;
    let (abgelehnt, ohne) = (crate::shadow::card_refused(), crate::shadow::buffers_without_card());
    eprintln!(
        "bild: mittel={:.4} schwarz={:.2} weiss={:.2} rosa={:.3} d1d3={:.2} karte_abgelehnt={} puffer_ohne_kopie={} n={}",
        w.mittel / n,
        w.schwarz / n,
        w.weiss / n,
        w.rosa / n,
        w.d1d3 / n,
        abgelehnt,
        ohne,
        w.n
    );
    *w = Window {
        letzte: Some(now),
        ..Default::default()
    };
}

/// Wie viele Bilder die Sonde gemessen hat, und ob sie an ist - fuer die
/// Summenzeile am Laufende.
#[allow(dead_code)]
pub(crate) fn totals() -> (u64, u64) {
    let n = WINDOW.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |w| w.n);
    (n, u64::from(on()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_is_a_multiple_of_256() {
        for width in [1u32, 3, 320, 1280, 1920, 3840, 4096] {
            let pitch = pitch_of(width);
            assert_eq!(pitch % 256, 0);
            assert!(pitch >= width * 4);
            assert!(pitch < width * 4 + 256);
        }
    }

    #[test]
    fn only_eight_bit_formats_are_read() {
        assert_eq!(readable(DXGI_FORMAT_R8G8B8A8_UNORM), Some(false));
        assert_eq!(readable(DXGI_FORMAT_B8G8R8A8_UNORM), Some(true));
        assert_eq!(readable(DXGI_FORMAT_R16G16B16A16_FLOAT), None);
    }

    #[test]
    fn the_window_holds_what_came_in() {
        let mut w = Window::default();
        w.mittel += 0.5;
        w.n += 1;
        assert_eq!(w.n, 1);
        assert!((w.mittel - 0.5).abs() < 1e-12);
    }
}
