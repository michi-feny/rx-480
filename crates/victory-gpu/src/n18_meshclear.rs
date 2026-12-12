//! N18: der Ersatzpuffer wird vor seiner Wiederverwendung geleert.
//!
//! Die RX 5700 XT ist RDNA1 und hat keine Mesh-Shader. `host.rs` legt dafuer
//! Ersatzpuffer an (`MeshEmuBuffers`: die Ping-Pong-Banken `pingpong.banks[0..2]`
//! bzw. die getrennten `slots`), und die werden **ueber die Frames hinweg
//! wiederverwendet**. D3D12 nullt nur die *erste* Auslieferung eines Puffers;
//! ab dem zweiten Mal steht in jedem Bereich die Aufzeichnung des vorigen
//! Frames. Ein Shader, der Datensatz, Stride oder Kapazitaet aus diesen Bytes
//! liest, liest einen Datensatz, den er glaubt - falsche Geometrie,
//! flackernde Teile (das Bild-Problem aus `BILD-PROBLEME-LAUF-235135.md`).
//!
//! `VICTORY_MESH_CLEAR=1` (Vorgabe **AUS**) leert den Anfang des Bereichs, den
//! dieser Datensatz als naechstes belegt, unmittelbar vor seiner
//! Aufzeichnung: `CopyBufferRegion` aus einem Puffer aus Nullen. Eine Zeile je
//! 10 s (und die erste sofort) sagt, wie oft und wie viel:
//! `geleert=<n> bytes=<n>`.
//!
//! Warum kein `ClearUnorderedAccessViewUint` (den nimmt das Labor,
//! `bau-neu26/crates/victory-gpu/src/mesh_clear.rs`): er braucht einen
//! Deskriptor in einem Heap, den die Liste **gesetzt hat**. `SetDescriptorHeaps`
//! setzt dabei jeden vorher gesetzten Heap ab, und jede frueher in derselben
//! Liste aufgezeichnete Deskriptor-Tabelle verliert ihren Heap - das ist die
//! Kette aus `0x887A0001` und `0x80070057` in den Labor-Laeufen w34-w43. Der
//! Weg ueber Nullen ist langweilig und wohlbestimmt: Nullen sind genau das,
//! was ein frischer Puffer haette. Er kostet Bandbreite statt Risiko.
//!
//! **Was hier NICHT geleert wird** (Bewusste Grenze des Auftrags, in der
//! Abnahme benannt): der Bereich ist auf [`MOST`] Byte gedeckelt. Ein
//! Ersatz-Slot ist in diesem Baum 2-32 MiB gross (`host.rs`,
//! `MeshEmuPingPong::slot_bytes_for`), bei ~5.000 Emulations-Draws je Frame
//! waere ein Leeren des *ganzen* Slots 10-160 GB je Frame. Der Deckel haelt den
//! Preis bei ~1,2 GB je Frame; dafuer ist nur der **Anfang** des Slots leer,
//! also der Teil, in dem die Gruppe 0 liegt.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

/// So viel wird je Wiederverwendung hoechstens geleert (256 KiB). Bei ~5.000
/// Emulations-Draws je Frame sind das ~1,2 GB je Frame - rund 2 ms, wenn der
/// Schalter an ist. Der Deckel ist eine Konstante und kein Schalter: der
/// Auftrag will einen Schalter, nicht drei.
const MOST: u64 = 256 << 10;

/// Ob dieser Text den Schalter einschaltet: nur `1/on/true/yes/ja/ein`
/// (Regel: falscher Name = still kaputt, also lieber aus als falsch an).
pub(crate) fn said_on(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "yes" | "ja" | "ein"
    )
}

/// `VICTORY_MESH_CLEAR` (Vorgabe **AUS**), live ueber `@mesh_clear=1` in
/// `skip.txt` ([`crate::switch::LiveFlag::MeshClear`]). Einmal gelesen.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = match crate::switch::live_override(crate::switch::LiveFlag::MeshClear) {
            Some(live) => live,
            None => std::env::var("VICTORY_MESH_CLEAR").is_ok_and(|v| said_on(&v)),
        };
        eprintln!("hier bin ich: MESH puffer clear an={}", u8::from(on));
        on
    })
}

/// Wie viel von `[offset, offset + want)` wirklich geleert wird: hoechstens
/// [`MOST`], hoechstens bis ans Ende des Puffers, auf vier Bytes abgerundet
/// (ein Puffer-Copy braucht keine groessere Ausrichtung, aber keine halben
/// Worte).
fn capped(want: u64, offset: u64, width: u64) -> u64 {
    let room = width.saturating_sub(offset);
    want.min(MOST).min(room) & !3
}

/// Ein Puffer aus Nullen in Karten-Speicher, je Groesse einmal gemacht.
struct Zeros {
    /// System-Speicher, vom System beim Anlegen genullt (eine UPLOAD-Heap-
    /// Resource ist die einzige, deren Inhalt D3D12 zusichert).
    upload: ID3D12Resource,
    /// Dieselben Nullen im Karten-Speicher, dauerhaft `COPY_SOURCE`: die
    /// Kopie je Wiederverwendung geht dann von VRAM nach VRAM statt ueber
    /// PCIe.
    vram: ID3D12Resource,
    size: u64,
    /// Ob `vram` die Nullen schon bekommen hat (auf der ersten Liste, die
    /// diesen Schalter benutzt).
    filled: bool,
}

static ZEROS: Mutex<Option<Zeros>> = Mutex::new(None);

fn make(device: &ID3D12Device, bytes: u64, zeros_upl: bool) -> Option<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: if zeros_upl {
            D3D12_HEAP_TYPE_UPLOAD
        } else {
            D3D12_HEAP_TYPE_DEFAULT
        },
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes.max(4),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_NONE,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain buffer of ours, created in the state it is used in.
    let state = if zeros_upl {
        D3D12_RESOURCE_STATE_GENERIC_READ
    } else {
        D3D12_RESOURCE_STATE_COPY_SOURCE
    };
    let result = unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
    };
    match result {
        Ok(()) => made,
        Err(e) => {
            tracing::warn!(error = %e, bytes, "no buffer of zeros to clear a reused scratch buffer from");
            None
        }
    }
}

/// Die Nullen fuer `bytes`, so gross wie noetig (hoechstens [`MOST`]).
fn zeros(device: &ID3D12Device, bytes: u64) -> Option<()> {
    let mut kept = ZEROS.lock().unwrap_or_else(|e| e.into_inner());
    if kept.as_ref().is_some_and(|z| z.size >= bytes) {
        return Some(());
    }
    let size = bytes.max(4).next_multiple_of(4096).min(MOST);
    let upload = make(device, size, true)?;
    let vram = make(device, size, false)?;
    eprintln!("hier bin ich: MESH puffer clear nullpuffer bytes={size}");
    *kept = Some(Zeros {
        upload,
        vram,
        size,
        filled: false,
    });
    Some(())
}

/// Leert den Anfang des Bereichs `[offset, offset + want)` von `resource`, den
/// dieser Datensatz als naechstes belegt. Aufzurufen, wenn der Puffer in
/// `UNORDERED_ACCESS` steht (`host::emu_begin_bank` / `emu_slot_to_uav` haben
/// ihn dorthin gebracht) - der Zustand bleibt danach derselbe.
pub(crate) fn clear(
    list: &crate::host::HostList,
    resource: &ID3D12Resource,
    offset: u64,
    want: u64,
) {
    // SAFETY: a plain query on a live buffer.
    let width = unsafe { resource.GetDesc() }.Width;
    let bytes = capped(want, offset, width);
    if bytes == 0 {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    if zeros(&host.device, bytes).is_none() {
        // Einmal sagen, dann schweigen: ohne Nullen wird nichts geleert.
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            eprintln!("hier bin ich: MESH puffer clear ohne nullpuffer - es wird nicht geleert");
        }
        return;
    }
    let mut kept = ZEROS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(z) = kept.as_mut() else {
        return;
    };
    let l = &list.list;
    if !z.filled {
        // Die Nullen einmal nach VRAM, danach ist jeder Clear ein Kopie
        // innerhalb des Karten-Speichers.
        let to_dest = [crate::host::transition(
            &z.vram,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )];
        let back = [crate::host::transition(
            &z.vram,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )];
        // SAFETY: an open list and two live buffers of ours, the copy source
        // (UPLOAD) is `GENERIC_READ` and `size` bytes of zeros long.
        unsafe {
            l.ResourceBarrier(&to_dest);
            l.CopyBufferRegion(&z.vram, 0, &z.upload, 0, z.size);
            l.ResourceBarrier(&back);
        }
        z.filled = true;
    }
    let to_dest = [crate::host::transition(
        resource,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_DEST,
    )];
    let back = [crate::host::transition(
        resource,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    )];
    // SAFETY: an open list, the caller's live scratch buffer and our own
    // buffer of zeros, which is at least `bytes` long.
    unsafe {
        l.ResourceBarrier(&to_dest);
        l.CopyBufferRegion(resource, offset, &z.vram, 0, bytes);
        l.ResourceBarrier(&back);
    }
    counted(bytes);
}

/// Der Zaehler der Abnahme: `geleert=<n> bytes=<n>`, hoechstens eine Zeile je
/// 10 s (und die erste sofort, damit ein kurzer Lauf sie auch hat).
fn counted(bytes: u64) {
    static N: AtomicU64 = AtomicU64::new(0);
    static B: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) + 1;
    let all = B.fetch_add(bytes, Ordering::Relaxed) + bytes;
    let now = crate::host::now_ms() | 1;
    let last = LAST.load(Ordering::Relaxed);
    if (last == 0 || now.saturating_sub(last) >= 10_000)
        && LAST
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        eprintln!("hier bin ich: MESH puffer clear geleert={n} bytes={all}");
        let _ = std::io::Write::flush(&mut std::io::stderr());
    }
}

#[cfg(test)]
mod tests {
    use super::{MOST, capped, said_on};

    #[test]
    fn only_a_named_word_switches_it_on() {
        for on in ["1", "on", "ON", "true", "yes", "ja", "ein", " 1 "] {
            assert!(said_on(on), "{on:?} should switch the clear on");
        }
        for off in ["", "0", "off", "nein", "no", "false", "2", "an", "aus"] {
            assert!(!said_on(off), "{off:?} should leave the clear off");
        }
    }

    #[test]
    fn the_clear_never_leaves_the_buffer_or_the_cap() {
        // The cap binds before the request.
        assert_eq!(capped(4 << 20, 0, 32 << 20), MOST);
        // The end of the buffer binds.
        assert_eq!(capped(MOST, (16 << 20) - 1024, 16 << 20), 1024);
        // Nothing left: nothing to clear.
        assert_eq!(capped(MOST, 16 << 20, 16 << 20), 0);
        assert_eq!(capped(MOST, 32 << 20, 16 << 20), 0);
        // A request below both, on four bytes (a size no copy can take).
        assert_eq!(capped(1022, 0, 32 << 20), 1020);
        assert_eq!(capped(1021, 0, 32 << 20), 1020);
    }
}
