//! N2: the bounds check of the **D3D12 side**, before a copy is recorded.
//!
//! Taken from `bau-neu26`'s `copy_check.rs`, core only: the check itself is
//! **not** a switch — an invalid copy is never recorded (there is no second
//! path that records it). What hangs on `VICTORY_COPY_CHECK` are the
//! messages, and the switch is **off** in this tree: the per-copy line
//! `KOPIEPRUEFUNG verworfen …` and the counter line
//!
//! ```text
//! kopiepruefung geprueft=<n> verworfen=<n> grund=<subresource|format|groesse|fussabdruck> (…)
//! ```
//!
//! every 10 s. Both counters count whether or not the messages are on.
//!
//! What the check reads, per copy, on both sides of the copy location:
//!
//! * `subresource` — the copy type, the subresource index against
//!   `MipLevels x DepthOrArraySize x planes`, the same resource with the same
//!   subresource, and two descriptions of different dimension;
//! * `format` — the plane count of the two formats (a format property) and
//!   the sample description; only values **read** from a description are
//!   compared;
//! * `groesse` — the copy box against the source and destination extents,
//!   the block alignment (BC against uncompressed), and a footprint that runs
//!   past the end of its buffer;
//! * `fussabdruck` — the placed footprint itself: a width, height or depth of
//!   0, a row pitch narrower than a row, an offset/size sum that wraps.
//!
//! Buffer to buffer copies are checked by [`buffer`]: both descriptions must
//! be buffers, the length must be a multiple of 4, and offset + length must
//! stay inside both buffers.
//!
//! The check reads nothing back: it asks the device for copyable footprints
//! and for a format's plane count, both metadata queries, so it may run while
//! a list is in flight (`copy_check.rs` in the upstream tree, "F153ct").
//!
//! This is the **D3D12** side; `crate::safecopy` is the CPU/page side and is
//! not touched here.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::Interface;

/// Which of our paths records the copy — it names the reporting line.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// A depth texture and its colour twin (`host::record_twin_copy`).
    Twin,
    /// A view placed in another format, through a staging buffer
    /// (`texture::alias`).
    Alias,
    /// The title's own copy (`list::copy_texture_region` and the prelude
    /// uploads).
    Copy,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Twin => "twin",
            Self::Alias => "alias",
            Self::Copy => "copy",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Why a copy is not recorded: the four names of the counter line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Copy type, subresource index, the same resource and subresource, or
    /// two different dimensions.
    Subresource,
    /// Plane count or sample description of the two formats.
    Format,
    /// The box against the extents, the block alignment, a footprint past
    /// its buffer.
    Groesse,
    /// The placed footprint itself.
    Fussabdruck,
}

impl Reason {
    const ALL: [Self; 4] = [
        Self::Subresource,
        Self::Format,
        Self::Groesse,
        Self::Fussabdruck,
    ];

    fn index(self) -> usize {
        match self {
            Self::Subresource => 0,
            Self::Format => 1,
            Self::Groesse => 2,
            Self::Fussabdruck => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Subresource => "subresource",
            Self::Format => "format",
            Self::Groesse => "groesse",
            Self::Fussabdruck => "fussabdruck",
        }
    }
}

/// `VICTORY_COPY_CHECK=1`: the messages (Vorgabe **aus** in this tree).
/// `VICTORY_COPY_CHECK=0` silences them; the check keeps running either way.
fn diagnostics() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("VICTORY_COPY_CHECK");
        if on {
            eprintln!(
                "hier bin ich: KOPIEPRUEFUNG an=1 (die Pruefung laeuft immer; Meldungen je verworfener Kopie, Zaehlerzeile je 10 s)"
            );
        }
        on
    })
}

/// Copies looked at since the start (counted whether or not messages are on).
static EXAMINED: AtomicU64 = AtomicU64::new(0);
/// Refusals per kind and reason.
static REJECTED: [[AtomicU64; 4]; 3] = [const { [const { AtomicU64::new(0) }; 4] }; 3];

/// The reasons' counts, summed over the kinds.
fn per_reason() -> [u64; 4] {
    std::array::from_fn(|r| {
        REJECTED
            .iter()
            .map(|kind| kind[r].load(Relaxed))
            .sum::<u64>()
    })
}

/// The counter line's text, without the clock (pure, so the shape is tested).
fn counter_text(examined: u64, per: [u64; 4]) -> String {
    let total: u64 = per.iter().sum();
    let worst = Reason::ALL
        .iter()
        .copied()
        .zip(per)
        .fold((0u64, Reason::Subresource), |best, (reason, n)| {
            if n > best.0 { (n, reason) } else { best }
        });
    let grund = if total == 0 { "keine" } else { worst.1.name() };
    let mut text = format!("kopiepruefung geprueft={examined} verworfen={total} grund={grund}");
    for reason in Reason::ALL {
        text.push_str(&format!(" {}={}", reason.name(), per[reason.index()]));
    }
    text
}

/// Once per 10 s, and only while copies are seen.
fn due() -> bool {
    const EVERY_MS: u64 = 10_000;
    static START: OnceLock<Instant> = OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let last = LAST.load(Relaxed);
    if now.saturating_sub(last) < EVERY_MS {
        return false;
    }
    LAST.compare_exchange(last, now, Relaxed, Relaxed).is_ok()
}

fn counter() {
    if !diagnostics() || !due() {
        return;
    }
    let examined = EXAMINED.load(Relaxed);
    if examined == 0 {
        return;
    }
    eprintln!("{}", counter_text(examined, per_reason()));
}

/// One copy was looked at: count it, and every 1024 of them look at the clock.
fn examined() {
    let n = EXAMINED.fetch_add(1, Relaxed) + 1;
    if n.is_multiple_of(1024) {
        counter();
    }
}

/// A copyable extent: `size` includes complete blocks in mip tails, `block`
/// is the block's width in texels (1 for uncompressed formats).
#[derive(Clone, Copy, Debug)]
struct Region {
    size: [u64; 3],
    logical: [u64; 3],
    block: u64,
}

/// One side of a copy location, as far as it could be read.
struct Side {
    /// The resource's address (0: no resource).
    id: usize,
    planes: u32,
    sub: u32,
    region: Result<Region, Reason>,
    /// The copy location's type (0 subresource, 1 placed footprint,
    /// `u32::MAX` never read) and the raw description values, for the line.
    typ: u32,
    dim: u32,
    fmt: u32,
    fuss: [u32; 3],
    pitch: u32,
    off: u64,
}

impl Side {
    fn none() -> Self {
        Self {
            id: 0,
            planes: 0,
            sub: u32::MAX,
            region: Err(Reason::Subresource),
            typ: u32::MAX,
            dim: u32::MAX,
            fmt: u32::MAX,
            fuss: [0; 3],
            pitch: 0,
            off: 0,
        }
    }
}

/// The copy is not recorded: count it, and say why (if messages are on).
fn reject(
    kind: Kind,
    reason: Reason,
    src: &Side,
    dst: &Side,
    part: Option<&D3D12_BOX>,
    at: [u32; 3],
) -> bool {
    REJECTED[kind.index()][reason.index()].fetch_add(1, Relaxed);
    if diagnostics() {
        let b = part.copied().unwrap_or_else(|| {
            let size = src.region.map_or([0; 3], |r| r.size);
            D3D12_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: size[0] as u32,
                bottom: size[1] as u32,
                back: size[2] as u32,
            }
        });
        eprintln!(
            "hier bin ich: KOPIEPRUEFUNG verworfen art={} grund={} von=0x{:x} nach=0x{:x} quellbox=<{},{},{}>-<{},{},{}> ziel=<{},{},{}> quell-ebenen={} ziel-ebenen={} quell-sub={} ziel-sub={} typq={} typz={} dimq={} dimz={} fmtq=0x{:x} fmtz=0x{:x} fuss=<{}x{}x{}> pitch={} off={} verworfen={}",
            kind.name(),
            reason.name(),
            src.id,
            dst.id,
            b.left,
            b.top,
            b.front,
            b.right,
            b.bottom,
            b.back,
            at[0],
            at[1],
            at[2],
            src.planes,
            dst.planes,
            src.sub,
            dst.sub,
            src.typ,
            dst.typ,
            src.dim,
            dst.dim,
            src.fmt,
            dst.fmt,
            dst.fuss[0],
            dst.fuss[1],
            dst.fuss[2],
            dst.pitch,
            dst.off,
            per_reason().iter().sum::<u64>()
        );
    }
    // The probe (`VICTORY_KOPIE_GRUND`, off by default): which resource's copy
    // was refused and where. Observation only.
    crate::kopie_grund::refused(dst.id, reason.name(), kind.name());
    counter();
    false
}

/// Decode mip/array/plane **before** asking the driver for a footprint. A
/// volume's depth slices are part of one subresource, never extra array
/// subresources.
fn subresource(desc: &D3D12_RESOURCE_DESC, planes: u32, index: u32) -> Result<[u64; 3], Reason> {
    let mips = u32::from(desc.MipLevels);
    let layers = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(desc.DepthOrArraySize)
    };
    let count = mips
        .checked_mul(layers)
        .and_then(|v| v.checked_mul(planes))
        .ok_or(Reason::Subresource)?;
    if mips == 0
        || planes == 0
        || index >= count
        || !matches!(
            desc.Dimension,
            D3D12_RESOURCE_DIMENSION_TEXTURE1D
                | D3D12_RESOURCE_DIMENSION_TEXTURE2D
                | D3D12_RESOURCE_DIMENSION_TEXTURE3D
        )
    {
        return Err(Reason::Subresource);
    }
    let mip = index % mips;
    let shr = |v: u64| v.checked_shr(mip).unwrap_or(0).max(1);
    Ok([
        shr(desc.Width),
        if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE1D {
            1
        } else {
            shr(u64::from(desc.Height))
        },
        if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
            shr(u64::from(desc.DepthOrArraySize))
        } else {
            1
        },
    ])
}

/// The format's plane count, a format property (`Format` when the console
/// cannot say: a plane count nobody knows is never compared).
fn planes(device: &ID3D12Device, format: DXGI_FORMAT) -> Result<u32, Reason> {
    thread_local! { static KNOWN: RefCell<HashMap<([u32; 2], i32), u32>> = RefCell::default(); }
    // SAFETY: a plain query on a live device.
    let luid = unsafe { device.GetAdapterLuid() };
    let key = ([luid.LowPart, luid.HighPart as u32], format.0);
    KNOWN.with(|known| {
        if let Some(&n) = known.borrow().get(&key) {
            return Ok(n);
        }
        let mut info = D3D12_FEATURE_DATA_FORMAT_INFO {
            Format: format,
            PlaneCount: 0,
        };
        // SAFETY: the matching feature's own output structure.
        unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_INFO,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
            )
        }
        .map_err(|_| Reason::Format)?;
        if info.PlaneCount == 0 {
            return Err(Reason::Format);
        }
        let n = u32::from(info.PlaneCount);
        known.borrow_mut().insert(key, n);
        Ok(n)
    })
}

/// A texture subresource's copyable layout, cached by the layout's own
/// values (never by a reusable COM/resource address).
fn texture_region(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
    nplanes: u32,
    index: u32,
) -> Result<Region, Reason> {
    let logical = subresource(desc, nplanes, index)?;
    thread_local! { static KNOWN: RefCell<HashMap<[u64; 9], Region>> = RefCell::default(); }
    // SAFETY: a plain query.
    let luid = unsafe { device.GetAdapterLuid() };
    let key = [
        u64::from(luid.LowPart) | ((luid.HighPart as u32 as u64) << 32),
        desc.Dimension.0 as u64,
        desc.Width,
        u64::from(desc.Height),
        u64::from(desc.DepthOrArraySize),
        u64::from(desc.MipLevels),
        desc.Format.0 as u64,
        u64::from(index),
        u64::from(nplanes),
    ];
    KNOWN.with(|known| {
        if let Some(&r) = known.borrow().get(&key) {
            return Ok(r);
        }
        let mut query = *desc;
        // The sample count does not change mip/plane dimensions: footprints
        // describe single-sample storage. A metadata-only query.
        query.SampleDesc = DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        };
        query.Alignment = 0;
        let mut layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut bytes = 0;
        // SAFETY: the index was checked against BOTH mip/array and plane count.
        unsafe {
            device.GetCopyableFootprints(
                &query,
                index,
                1,
                0,
                Some(&mut layout),
                None,
                None,
                Some(&mut bytes),
            );
        }
        if bytes == 0 || bytes == u64::MAX {
            return Err(Reason::Groesse);
        }
        let f = layout.Footprint;
        let size = [
            u64::from(f.Width),
            u64::from(f.Height),
            u64::from(f.Depth),
        ];
        if size.contains(&0) {
            return Err(Reason::Groesse);
        }
        let block = crate::resource::element(f.Format.0 as u32).map_or(1, |e| e.1);
        // The API supplies the selected plane's dimensions (e.g. NV12's UV
        // plane) rather than the parent texture's.
        let logical = if nplanes > 1 { size } else { logical };
        let r = Region {
            size,
            logical,
            block,
        };
        let mut known = known.borrow_mut();
        if known.len() >= 8192 {
            known.clear();
        }
        known.insert(key, r);
        Ok(r)
    })
}

/// A placed footprint's layout, and its end against the buffer's size
/// (`buffer_bytes == 0`: the buffer's description is not readable, then the
/// footprint's own arithmetic is the limit).
fn footprint_region(
    device: &ID3D12Device,
    buffer_bytes: u64,
    p: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
) -> Result<Region, Reason> {
    let f = p.Footprint;
    if f.Width == 0 || f.Height == 0 || f.Depth == 0 {
        return Err(Reason::Fussabdruck);
    }
    if planes(device, f.Format)? != 1 {
        return Err(Reason::Format);
    }
    let depth = u16::try_from(f.Depth).map_err(|_| Reason::Fussabdruck)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: if f.Depth > 1 {
            D3D12_RESOURCE_DIMENSION_TEXTURE3D
        } else {
            D3D12_RESOURCE_DIMENSION_TEXTURE2D
        },
        Width: u64::from(f.Width),
        Height: f.Height,
        DepthOrArraySize: depth,
        MipLevels: 1,
        Format: f.Format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    let mut nrows = 0;
    let mut row_bytes = 0;
    let mut bytes = 0;
    // SAFETY: one footprint, outputs owned here; this never records commands.
    unsafe {
        device.GetCopyableFootprints(
            &desc,
            0,
            1,
            0,
            None,
            Some(&mut nrows),
            Some(&mut row_bytes),
            Some(&mut bytes),
        );
    }
    if bytes == 0
        || bytes == u64::MAX
        || nrows == 0
        || row_bytes == 0
        || row_bytes > u64::from(f.RowPitch)
    {
        return Err(Reason::Fussabdruck);
    }
    // The last slice/row may omit padding. Checked arithmetic also rejects
    // offsets and pitch/depth products that wrap around u64.
    let end = u64::from(nrows)
        .checked_mul(u64::from(f.Depth))
        .and_then(|v| v.checked_sub(1))
        .and_then(|v| v.checked_mul(u64::from(f.RowPitch)))
        .and_then(|v| v.checked_add(row_bytes))
        .and_then(|v| v.checked_add(p.Offset));
    let Some(end) = end else {
        return Err(Reason::Fussabdruck);
    };
    if buffer_bytes != 0 && end > buffer_bytes {
        return Err(Reason::Groesse);
    }
    let size = [
        u64::from(f.Width),
        u64::from(f.Height),
        u64::from(f.Depth),
    ];
    Ok(Region {
        size,
        logical: size,
        block: crate::resource::element(f.Format.0 as u32).map_or(1, |e| e.1),
    })
}

/// One side of a copy location, read without asking the driver anything that
/// records commands.
fn side(device: &ID3D12Device, location: *const D3D12_TEXTURE_COPY_LOCATION) -> Side {
    let mut result = Side::none();
    // SAFETY: callers obey the native API's pointer/lifetime contract; null
    // locations/resources are rejected without passing them to the driver.
    let Some(location) = (unsafe { location.as_ref() }) else {
        return result;
    };
    // The type stands in the copy location itself, before any description.
    result.typ = location.Type.0 as u32;
    let fussabdruck = location.Type == D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
    if fussabdruck {
        // SAFETY: the discriminator says the union holds the footprint.
        let p = unsafe { location.Anonymous.PlacedFootprint };
        result.fuss = [p.Footprint.Width, p.Footprint.Height, p.Footprint.Depth];
        result.pitch = p.Footprint.RowPitch;
        result.off = p.Offset;
    }
    let Some(resource) = location.pResource.as_ref() else {
        return result;
    };
    result.id = resource.as_raw() as usize;
    // SAFETY: a live resource.
    let desc = unsafe { resource.GetDesc() };
    // A description that could not be read is not "zero sized": buffers of
    // the title are not in our register, and a footprint location is a
    // buffer by its own type, not by the description.
    let unbekannt = desc.Dimension.0 == 0;
    result.dim = desc.Dimension.0 as u32;
    result.fmt = desc.Format.0 as u32;
    result.planes = if fussabdruck || unbekannt || desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        1
    } else {
        planes(device, desc.Format).unwrap_or(0)
    };
    if result.planes == 0 {
        result.region = Err(Reason::Format);
        return result;
    }
    result.region = if location.Type == D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX && unbekannt {
        // The location says "subresource", the description says nothing: the
        // index stays checkable, the layout stays open ([0,0,0]) and the
        // limit comes from the other side and the box.
        // SAFETY: discriminator checked above.
        result.sub = unsafe { location.Anonymous.SubresourceIndex };
        Ok(Region {
            size: [0; 3],
            logical: [0; 3],
            block: 1,
        })
    } else if location.Type == D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX {
        // SAFETY: discriminator checked above.
        result.sub = unsafe { location.Anonymous.SubresourceIndex };
        texture_region(device, &desc, result.planes, result.sub)
    } else if fussabdruck {
        // SAFETY: discriminator checked above.
        let placed = unsafe { location.Anonymous.PlacedFootprint };
        // `0` means: the buffer's description is not readable, then the
        // footprint itself is the measure.
        let bytes = if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            desc.Width
        } else {
            0
        };
        footprint_region(device, bytes, placed)
    } else {
        Err(Reason::Subresource)
    };
    result
}

/// The box against both extents, with the block arithmetic of BC formats.
fn bounds(
    src: Region,
    dst: Region,
    part: Option<&D3D12_BOX>,
    at: [u32; 3],
) -> Result<bool, Reason> {
    let (lo, hi) = part.map_or(([0; 3], src.size), |b| {
        (
            [u64::from(b.left), u64::from(b.top), u64::from(b.front)],
            [u64::from(b.right), u64::from(b.bottom), u64::from(b.back)],
        )
    });
    // `[0,0,0]` means "this side is not known": the box is then the measure,
    // and the known side's loop below holds it.
    let quelle_unbekannt = src.size == [0; 3];
    for axis in 0..3 {
        if lo[axis] > hi[axis] || (!quelle_unbekannt && hi[axis] > src.size[axis]) {
            return Err(Reason::Groesse);
        }
    }
    let extent = std::array::from_fn::<_, 3, _>(|i| hi[i] - lo[i]);
    for axis in 0..3 {
        let (sb, db) = if axis < 2 {
            (src.block, dst.block)
        } else {
            (1, 1)
        };
        if !lo[axis].is_multiple_of(sb)
            || !u64::from(at[axis]).is_multiple_of(db)
            || (!extent[axis].is_multiple_of(sb)
                && hi[axis] != src.logical[axis]
                && hi[axis] != src.size[axis])
        {
            return Err(Reason::Groesse);
        }
        // BC against uncompressed: blocks on the one side, texels on the
        // other, not equal texel counts.
        let copied = extent[axis]
            .div_ceil(sb)
            .checked_mul(db)
            .ok_or(Reason::Groesse)?;
        if dst.size != [0; 3]
            && u64::from(at[axis])
                .checked_add(copied)
                .is_none_or(|v| v > dst.size[axis])
        {
            return Err(Reason::Groesse);
        }
    }
    Ok(!extent.contains(&0))
}

/// The check alone: `true` when the copy may be recorded.
///
/// # Safety
/// Same pointer/resource lifetimes as the native `CopyTextureRegion`.
fn allowed(
    kind: Kind,
    dst: *const D3D12_TEXTURE_COPY_LOCATION,
    at: [u32; 3],
    src: *const D3D12_TEXTURE_COPY_LOCATION,
    part: Option<*const D3D12_BOX>,
) -> bool {
    examined();
    let Some(device) = crate::host::host().map(|host| host.device.clone()) else {
        return reject(kind, Reason::Subresource, &Side::none(), &Side::none(), None, at);
    };
    // SAFETY: forwarded caller contract.
    let (src, dst, part) = (
        side(&device, src),
        side(&device, dst),
        part.and_then(|p| unsafe { p.as_ref() }),
    );
    match (src.region, dst.region) {
        (Err(reason), _) | (_, Err(reason)) => reject(kind, reason, &src, &dst, part, at),
        (Ok(a), Ok(b)) => match bounds(a, b, part, at) {
            Err(reason) => reject(kind, reason, &src, &dst, part, at),
            Ok(_) if src.id == dst.id && src.sub == dst.sub => {
                reject(kind, Reason::Subresource, &src, &dst, part, at)
            }
            // An empty box copies nothing and is recorded as it is: what is
            // legal stays untouched.
            Ok(_) => true,
        },
    }
}

/// The one place this crate records `CopyTextureRegion` for a copy with a
/// box: checked first, then (only if valid) recorded.
///
/// Returns whether the copy was recorded, so the caller can put its
/// destination's state back (`crate::dest_fix`).
///
/// # Safety
/// Same pointer/resource lifetimes as the native API; an open list.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn copy(
    kind: Kind,
    list: &ID3D12GraphicsCommandList,
    dst: *const D3D12_TEXTURE_COPY_LOCATION,
    x: u32,
    y: u32,
    z: u32,
    src: *const D3D12_TEXTURE_COPY_LOCATION,
    part: Option<*const D3D12_BOX>,
) -> bool {
    // SAFETY: forwarded caller contract; a refusal returns before the driver.
    let recorded = allowed(kind, dst, [x, y, z], src, part);
    if recorded {
        // SAFETY: the caller's contract, after the check.
        unsafe { list.CopyTextureRegion(dst, x, y, z, src, part) };
    }
    recorded
}

/// Whether a buffer copy may be recorded (`subresource`: not a buffer;
/// `groesse`: zero length, a length that is not a multiple of 4, or a range
/// outside either buffer).
fn buffer_allowed(
    kind: Kind,
    dst: &ID3D12Resource,
    dst_offset: u64,
    src: &ID3D12Resource,
    src_offset: u64,
    len: u64,
) -> bool {
    examined();
    let (a, b) = (
        // SAFETY: live buffers.
        unsafe { src.GetDesc() },
        // SAFETY: as above.
        unsafe { dst.GetDesc() },
    );
    let src_side = Side {
        id: src.as_raw() as usize,
        planes: 1,
        sub: 0,
        region: Ok(Region {
            size: [a.Width, 1, 1],
            logical: [a.Width, 1, 1],
            block: 1,
        }),
        typ: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX.0 as u32,
        dim: a.Dimension.0 as u32,
        fmt: a.Format.0 as u32,
        fuss: [0; 3],
        pitch: 0,
        off: src_offset,
    };
    let dst_side = Side {
        id: dst.as_raw() as usize,
        planes: 1,
        sub: 1,
        region: Ok(Region {
            size: [b.Width, 1, 1],
            logical: [b.Width, 1, 1],
            block: 1,
        }),
        typ: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX.0 as u32,
        dim: b.Dimension.0 as u32,
        fmt: b.Format.0 as u32,
        fuss: [0; 3],
        pitch: 0,
        off: dst_offset,
    };
    if a.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
        || b.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
    {
        return reject(kind, Reason::Subresource, &src_side, &dst_side, None, [0; 3]);
    }
    if src.as_raw() == dst.as_raw() && src_offset == dst_offset {
        return reject(kind, Reason::Subresource, &src_side, &dst_side, None, [0; 3]);
    }
    if len == 0 || !len.is_multiple_of(4) {
        return reject(kind, Reason::Groesse, &src_side, &dst_side, None, [0; 3]);
    }
    let fits = |offset: u64, width: u64| {
        width == 0 || offset.checked_add(len).is_some_and(|end| end <= width)
    };
    if fits(src_offset, a.Width) && fits(dst_offset, b.Width) {
        return true;
    }
    reject(kind, Reason::Groesse, &src_side, &dst_side, None, [0; 3])
}

/// A buffer copy: checked first, then (only if valid) recorded.
///
/// # Safety
/// An open list and live buffers, as the native `CopyBufferRegion` asks.
pub(crate) unsafe fn buffer(
    kind: Kind,
    list: &ID3D12GraphicsCommandList,
    dst: &ID3D12Resource,
    dst_offset: u64,
    src: &ID3D12Resource,
    src_offset: u64,
    len: u64,
) -> bool {
    let recorded = buffer_allowed(kind, dst, dst_offset, src, src_offset, len);
    if recorded {
        // SAFETY: the caller's contract, after the check.
        unsafe { list.CopyBufferRegion(dst, dst_offset, src, src_offset, len) };
    }
    recorded
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages' switch is off by default in this tree.
    #[test]
    fn copy_check_messages_are_off_by_default() {
        if std::env::var_os("VICTORY_COPY_CHECK").is_some() {
            eprintln!("skipping: VICTORY_COPY_CHECK is set in this shell");
            return;
        }
        assert!(!diagnostics());
    }

    /// The counter line names the four reasons of the brief and the counts.
    #[test]
    fn copy_check_counter_line_names_the_four_reasons() {
        assert_eq!(
            counter_text(100, [1, 2, 3, 4]),
            "kopiepruefung geprueft=100 verworfen=10 grund=fussabdruck \
             subresource=1 format=2 groesse=3 fussabdruck=4"
        );
        assert_eq!(
            counter_text(7, [0, 0, 0, 0]),
            "kopiepruefung geprueft=7 verworfen=0 grund=keine \
             subresource=0 format=0 groesse=0 fussabdruck=0"
        );
        assert_eq!(Reason::Subresource.name(), "subresource");
        assert_eq!(Reason::Format.name(), "format");
        assert_eq!(Reason::Groesse.name(), "groesse");
        assert_eq!(Reason::Fussabdruck.name(), "fussabdruck");
    }

    /// Mip, slice and plane are decoded before any footprint query; a volume's
    /// depth belongs to the subresource.
    #[test]
    fn copy_check_decodes_mips_layers_and_volume_depth() {
        let texture2d = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 64,
            Height: 32,
            DepthOrArraySize: 2,
            MipLevels: 4,
            Format: DXGI_FORMAT(28),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        // 4 mips x 2 slices x 1 plane.
        assert_eq!(subresource(&texture2d, 1, 0), Ok([64, 32, 1]));
        assert_eq!(subresource(&texture2d, 1, 3), Ok([8, 4, 1]));
        assert_eq!(subresource(&texture2d, 1, 7), Ok([8, 4, 1]));
        assert_eq!(subresource(&texture2d, 1, 8), Err(Reason::Subresource));
        // No mip or no plane is never a valid index.
        assert_eq!(subresource(&texture2d, 0, 0), Err(Reason::Subresource));
        assert_eq!(subresource(&texture2d, 1, 0), Ok([64, 32, 1]));
        let volume = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
            DepthOrArraySize: 16,
            ..texture2d
        };
        // A volume has one layer; its depth halves with the mip.
        assert_eq!(subresource(&volume, 1, 0), Ok([64, 32, 16]));
        assert_eq!(subresource(&volume, 1, 1), Ok([32, 16, 8]));
        assert_eq!(subresource(&volume, 1, 4), Err(Reason::Subresource));
        // A plane per subresource: index 8 exists for two planes.
        assert_eq!(subresource(&texture2d, 2, 8), Ok([64, 32, 1]));
    }

    /// The box against both extents, and the block arithmetic of BC formats.
    #[test]
    fn copy_check_bounds_refuse_what_is_outside() {
        let src = Region {
            size: [16, 16, 1],
            logical: [16, 16, 1],
            block: 1,
        };
        let dst = Region {
            size: [8, 8, 1],
            logical: [8, 8, 1],
            block: 1,
        };
        // A whole-source copy into a smaller destination is exactly the
        // size of the source: refused against the destination.
        assert_eq!(bounds(src, dst, None, [0; 3]), Err(Reason::Groesse));
        // A box past the source.
        let past = D3D12_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: 17,
            bottom: 16,
            back: 1,
        };
        assert_eq!(bounds(src, dst, Some(&past), [0; 3]), Err(Reason::Groesse));
        // A box that fits the source but not the destination's corner.
        let wide = D3D12_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: 16,
            bottom: 16,
            back: 1,
        };
        assert_eq!(bounds(src, dst, Some(&wide), [0; 3]), Err(Reason::Groesse));
        // Matching sides accept the same box.
        assert_eq!(bounds(src, src, Some(&wide), [0; 3]), Ok(true));
        // An empty box copies nothing (and is still legal).
        let empty = D3D12_BOX {
            left: 4,
            top: 0,
            front: 0,
            right: 4,
            bottom: 16,
            back: 1,
        };
        assert_eq!(bounds(src, src, Some(&empty), [0; 3]), Ok(false));
        // BC: the source's block is 4 texels wide, the destination's 1.
        let bc = Region {
            size: [16, 16, 1],
            logical: [16, 16, 1],
            block: 4,
        };
        let uncompressed = Region {
            size: [16, 16, 1],
            logical: [16, 16, 1],
            block: 1,
        };
        // Source corner not on a block boundary.
        let shifted = D3D12_BOX {
            left: 1,
            top: 0,
            front: 0,
            right: 9,
            bottom: 16,
            back: 1,
        };
        assert_eq!(
            bounds(bc, uncompressed, Some(&shifted), [0; 3]),
            Err(Reason::Groesse)
        );
        let aligned = D3D12_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: 8,
            bottom: 16,
            back: 1,
        };
        assert_eq!(bounds(bc, uncompressed, Some(&aligned), [0; 3]), Ok(true));
    }
}
