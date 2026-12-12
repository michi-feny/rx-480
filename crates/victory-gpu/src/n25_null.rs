//! N25 — die Null-Sicht kopieren statt leer lassen.
//!
//! A texture the title placed in its own memory, with an *unordered access*
//! view: the host makes no view for it (`descriptor/host.rs`: "placed
//! unordered texture view not mirrored"), the slot gets a null view, and what
//! a shader writes through it is lost. This module gives such a slot a real
//! texture instead, keeps what is written in it, and copies it back into the
//! host copy that the shader views of that texture read —
//! `VICTORY_NULL_COPY=1`, **off by default** (without it nothing here runs
//! and the 15 warnings of a world run stay exactly as they are).
//!
//! Why the rescue cannot simply be the title's own texture: a texture the
//! title places without `ALLOW_UNORDERED_ACCESS` takes no unordered access
//! view on the host (`fits()` in `descriptor/host.rs` refuses it), and a
//! block-compressed one takes none at all. The rescue is therefore a texture
//! of its own with the same description but that flag; one copy brings the
//! host copy's current content in before a list writes it, and one copy takes
//! what was written back when the list closes. Both copies are between two
//! textures of the same format and shape, which is what `CopyResource` needs.
//!
//! What is *not* copied back: the title's own memory at the placed address
//! (the address it may read on its CPU). That is what `crate::texback` does
//! for the kinds it knows; for these textures it is not built, so a title
//! read in between sees what it saw before (the same one-frame-behind
//! behaviour `crate::texback` documents, only without the catch-up at all).
//!
//! Two things to know before trusting it:
//! * The copies are recorded into the list that binds the view, from the
//!   point where its draw is prepared (before the draw) and from its close
//!   (after it). A shader that reads the same texture again *later in the
//!   same list* still reads the copy from before the write.
//! * A rescue texture in two lists that are recorded at the same time (five
//!   recording threads) is moved between states by both; the states it is
//!   told are its own (this module's), not the host's, so nothing here
//!   confuses the host's state tracking, but a racing pair can order the two
//!   copies of one list against the other's write. One view, one pass per
//!   frame is what it is written for.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Graphics::Direct3D12::*;

/// Host states, as `list.rs` and `host.rs` name them.
const COMMON: u32 = 0;
const UNORDERED_ACCESS: u32 = 0x8;
const COPY_DEST: u32 = 0x400;
const COPY_SOURCE: u32 = 0x800;

/// Whether the rescue is on (`VICTORY_NULL_COPY=1|on|true|yes`, or
/// `@null_copy=1` in `skip.txt`; default off).
pub(crate) fn on() -> bool {
    static ENV: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    let env = *ENV.get_or_init(|| {
        std::env::var("VICTORY_NULL_COPY").ok().map(|v| {
            let v = v.trim().to_ascii_lowercase();
            v == "1" || v == "on" || v == "true" || v == "yes"
        })
    });
    crate::switch::resolve_live(crate::switch::LiveFlag::NullCopy, env)
}

/// What an unmirrored view names: the placed texture's width, height, format
/// and the view's dimension. The breakdown of the cases is kept by this.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Art {
    pub(crate) width: u64,
    pub(crate) height: u32,
    /// The console format the placed texture's description names.
    pub(crate) format: u32,
    /// The view's dimension word (1D, 1D array, 2D, 2D array, 3D, cube).
    pub(crate) dimension: u32,
}

impl std::fmt::Display for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}x{}f{}d{}",
            self.width,
            self.height,
            crate::resource::pc_format(self.format),
            self.dimension
        )
    }
}

/// The kind `view` of the placed texture `resource` names.
fn art_of(resource: &[u32; 14], view: &[u32; 16]) -> Art {
    let (width, height) = crate::resource::placed_size(resource).unwrap_or((0, 0));
    Art { width, height, format: resource[8], dimension: view[1] }
}

/// Since the start: how often a placed texture's unordered view was not
/// mirrored, and of which kinds.
static FAELLE: AtomicU64 = AtomicU64::new(0);
static ARTEN: Mutex<Vec<(Art, u64)>> = Mutex::new(Vec::new());

/// One unmirrored placed unordered texture view: count it, and say the
/// breakdown at the fifteenth case (the number a world run of
/// `plans/rx480/daten/LOG-BASELINE-212123.md` logged) and at every power of
/// two after it. Called for every such view, with the switch on or off: the
/// numbers are what the switch's effect is measured against.
pub(crate) fn note_unmirrored(resource: &[u32; 14], view: &[u32; 16]) {
    let art = art_of(resource, view);
    let n = FAELLE.fetch_add(1, Ordering::Relaxed) + 1;
    let mut arten = ARTEN.lock().unwrap_or_else(|e| e.into_inner());
    match arten.iter_mut().find(|(a, _)| *a == art) {
        Some((_, k)) => *k += 1,
        None => arten.push((art, 1)),
    }
    if n == 15 || n.is_power_of_two() {
        let mut text = String::new();
        for (a, k) in arten.iter() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&format!("{a}:{k}"));
        }
        eprintln!(
            "hier bin ich: n25 vorher faelle={n} arten={} [{text}]",
            arten.len()
        );
    }
}

/// Why a case got no rescue (and keeps the null view it always had).
#[derive(Clone, Copy, Debug)]
enum Grund {
    KeinTitel = 0,
    KeineKopie = 1,
    KopieAbLevel = 2,
    KeinUav = 3,
    NichtAngelegt = 4,
}

static UNMOEGLICH: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn miss(grund: Grund) {
    let n = UNMOEGLICH[grund as usize].fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        eprintln!("hier bin ich: n25 unmoeglich grund={grund:?} n={n}");
    }
}

/// Whether PCs D3D12 takes an unordered access view of `format`: not of a
/// block-compressed one (BC1-BC7) and not of a depth one.
fn uav_faehig(format: u32) -> bool {
    const BC: std::ops::RangeInclusive<u32> = 70..=84;
    const BC6H_BC7: std::ops::RangeInclusive<u32> = 95..=98;
    let depth = crate::resource::DEPTH_FORMATS
        .iter()
        .any(|&(typed, typeless)| typed == format || typeless == format);
    !BC.contains(&format) && !BC6H_BC7.contains(&format) && !depth
}

/// One texture's rescue.
struct Rettung {
    /// Our texture with `ALLOW_UNORDERED_ACCESS`: the same description as the
    /// host copy, so a copy between the two is allowed.
    ziel: ID3D12Resource,
    /// The host copy the shader views of the texture read.
    copy: Arc<crate::resource::HostTexture>,
    /// The placed texture's resource (at its address), for its host copy's
    /// state in a list.
    title: crate::object::This,
    /// The texture's bytes: what a copy-back moved.
    bytes: u64,
    /// The host state `ziel` is left in (this module's own, not the host's).
    state: AtomicU32,
    /// The recording (`HostList::use_id`) it was last copied for, so one list
    /// copies each texture once.
    copied_for: AtomicU64,
}

// SAFETY: free-threaded D3D12 objects, as `Host` holds them; the registry is
// behind a mutex and the state is atomic.
unsafe impl Send for Rettung {}
// SAFETY: as above.
unsafe impl Sync for Rettung {}

/// A rescue by the address it stands for and the description's shape.
type Schluessel = (u64, [u32; 6]);

static RETTUNGEN: Mutex<Vec<(Schluessel, Arc<Rettung>)>> = Mutex::new(Vec::new());

fn schluessel(address: u64, resource: &[u32; 14]) -> Schluessel {
    // Dimension, width (two words), height, depth and levels, format.
    (address, [resource[0], resource[4], resource[5], resource[6], resource[7], resource[8]])
}

fn find(key: &Schluessel) -> Option<Arc<Rettung>> {
    let rettungen = RETTUNGEN.lock().unwrap_or_else(|e| e.into_inner());
    rettungen.iter().find(|(k, _)| k == key).map(|(_, r)| r.clone())
}

/// The texture the slot of an unmirrored unordered view of the placed texture
/// `resource` gets instead of the null view, or `None` (the slot gets the null
/// view, as before). The caller makes the unordered access view of it.
pub(crate) fn rescue(resource: &[u32; 14], view: &[u32; 16]) -> Option<ID3D12Resource> {
    if !on() {
        return None;
    }
    let address = u64::from(view[10]) | u64::from(view[11]) << 32;
    let key = schluessel(address, resource);
    if let Some(rettung) = find(&key) {
        return Some(rettung.ziel.clone());
    }
    let rettung = make(&key, resource, view[0])?;
    let mut rettungen = RETTUNGEN.lock().unwrap_or_else(|e| e.into_inner());
    // Another thread may have made it meanwhile: one copy of it is enough.
    if let Some((_, andere)) = rettungen.iter().find(|(k, _)| *k == key) {
        return Some(andere.ziel.clone());
    }
    rettungen.push((key, rettung.clone()));
    Some(rettung.ziel.clone())
}

fn make(key: &Schluessel, resource: &[u32; 14], sicht: u32) -> Option<Arc<Rettung>> {
    let host = crate::host::host()?;
    let address = key.0;
    let Some(title) = crate::resource::existing_texture_at(address, resource)
        .or_else(|| crate::resource::texture_at(address, resource))
    else {
        miss(Grund::KeinTitel);
        return None;
    };
    let Some(copy) = crate::resource::host_copy(title) else {
        miss(Grund::KeineKopie);
        return None;
    };
    // A copy that holds levels from `base` on has another shape than the
    // texture the view describes: no copy between the two.
    if copy.base != 0 {
        miss(Grund::KopieAbLevel);
        return None;
    }
    // SAFETY: a live texture of ours.
    let source = unsafe { copy.texture.GetDesc() };
    let own = source.Format.0 as u32;
    if !uav_faehig(own) {
        miss(Grund::KeinUav);
        return None;
    }
    // An unordered access view must name the copy's format or one of its
    // family (its typeless one, or the colour twin of an sRGB one).
    let want = crate::resource::pc_format(sicht);
    if want != own && crate::resource::family(want) != crate::resource::family(own) {
        miss(Grund::KeinUav);
        return None;
    }
    let mut desc = source;
    desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain committed resource of the card's default heap, no
    // initial data; `desc` is `source` with the one flag added.
    let made = unsafe {
        host.device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
            .ok()?;
        made?
    };
    let bytes = crate::resource::placed_bytes(resource).unwrap_or(0);
    Some(Arc::new(Rettung {
        ziel: made,
        copy,
        title,
        bytes,
        state: AtomicU32::new(COMMON),
        copied_for: AtomicU64::new(0),
    }))
}

/// Moves the rescue to `to` in `list`, from the state this module left it in.
fn move_state(list: &crate::host::HostList, rettung: &Rettung, to: u32) {
    let from = rettung.state.swap(to, Ordering::Relaxed);
    if from == to {
        return;
    }
    let barrier = crate::host::transition(
        &rettung.ziel,
        D3D12_RESOURCE_STATES(from as i32),
        D3D12_RESOURCE_STATES(to as i32),
    );
    // SAFETY: an open list and a live texture (`rettung` holds it).
    unsafe { list.list.barriers(&[barrier]) };
}

/// A draw or dispatch of `list` writes the unmirrored unordered view `view` of
/// the placed texture `resource`: the rescue gets the host copy's content and
/// is left in the state the shaders write it in. Its close copies it back
/// ([`land`]).
pub(crate) fn written(list: &crate::host::HostList, resource: &[u32; 14], view: &[u32; 16]) {
    if !on() {
        return;
    }
    let address = u64::from(view[10]) | u64::from(view[11]) << 32;
    let Some(rettung) = find(&schluessel(address, resource)) else {
        return;
    };
    let use_id = list.use_id();
    if rettung.copied_for.swap(use_id, Ordering::Relaxed) == use_id {
        return;
    }
    // What the host copy holds (the shader views read it) goes in first.
    crate::list::ensure_state(list, rettung.title, COPY_SOURCE);
    move_state(list, &rettung, COPY_DEST);
    // SAFETY: an open list; two live textures of one description, the copy's
    // from the host copy's state (`ensure_state`) to the state a copy writes.
    unsafe { list.list.CopyResource(&rettung.ziel, &rettung.copy.texture) };
    move_state(list, &rettung, UNORDERED_ACCESS);
}

/// Since the start: how many copy-backs ran (one per list that wrote a
/// rescued view), and the bytes they moved.
static GERETTET: AtomicU64 = AtomicU64::new(0);
static GERETTET_BYTES: AtomicU64 = AtomicU64::new(0);

/// The rescues `list` wrote go back into the host copies the shader views of
/// their textures read, at the list's close (`crate::host::HostList::close`).
pub(crate) fn land(list: &crate::host::HostList) {
    if !on() {
        return;
    }
    let use_id = list.use_id();
    let rettungen: Vec<Arc<Rettung>> = {
        let all = RETTUNGEN.lock().unwrap_or_else(|e| e.into_inner());
        all.iter()
            .filter(|(_, r)| {
                r.copied_for.load(Ordering::Relaxed) == use_id
                    && r.state.load(Ordering::Relaxed) != COMMON
            })
            .map(|(_, r)| r.clone())
            .collect()
    };
    for rettung in rettungen {
        move_state(list, &rettung, COPY_SOURCE);
        crate::list::ensure_state(list, rettung.title, COPY_DEST);
        // SAFETY: an open list; the two live textures of one description, the
        // host copy's from the state a copy writes it in.
        unsafe { list.list.CopyResource(&rettung.copy.texture, &rettung.ziel) };
        move_state(list, &rettung, COMMON);
        let n = GERETTET.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = GERETTET_BYTES.fetch_add(rettung.bytes, Ordering::Relaxed) + rettung.bytes;
        if n.is_power_of_two() {
            eprintln!("hier bin ich: n25 kopie gerettet={n} bytes={bytes}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(width: u32, height: u32, format: u32) -> [u32; 14] {
        let mut words = [0u32; 14];
        words[0] = 3; // TEXTURE_2D
        words[4] = u64::from(width) as u32;
        words[5] = (u64::from(width) >> 32) as u32;
        words[6] = height;
        words[7] = 1; // one level, one slice
        words[8] = format;
        words
    }

    fn view(dimension: u32, address: u64) -> [u32; 16] {
        let mut words = [0u32; 16];
        words[1] = dimension;
        words[10] = address as u32;
        words[11] = (address >> 32) as u32;
        words
    }

    /// The breakdown says what the 15 cases of a world run are: the texture's
    /// size, its format and the view's dimension, not the raw words.
    #[test]
    fn the_breakdown_names_size_format_and_dimension() {
        let resource = placed(1024, 1024, 98);
        let art = art_of(&resource, &view(4, 0));
        assert_eq!(art.width, 1024);
        assert_eq!(art.height, 1024);
        assert_eq!(art.format, 98);
        assert_eq!(art.dimension, 4);
        // The line reads with the PC's format number (BC7_UNORM = 98).
        assert_eq!(art.to_string(), "1024x1024f98d4");
    }

    /// The same texture in another view dimension is another kind; the same
    /// kind counts together.
    #[test]
    fn a_breakdown_kind_is_size_format_and_dimension() {
        assert_ne!(art_of(&placed(256, 256, 98), &view(4, 0)), art_of(&placed(256, 256, 98), &view(5, 0)));
        assert_eq!(art_of(&placed(256, 256, 98), &view(4, 0x1000)), art_of(&placed(256, 256, 98), &view(4, 0x2000)));
    }

    /// Block-compressed and depth formats take no unordered access view on
    /// the host: those cases are counted as impossible, they get no rescue.
    #[test]
    fn block_compressed_and_depth_formats_take_no_uav() {
        assert!(!uav_faehig(98)); // BC7_UNORM
        assert!(!uav_faehig(70)); // BC1_TYPELESS
        assert!(!uav_faehig(84)); // BC5_SNORM
        assert!(!uav_faehig(96)); // BC6H_SF16
        assert!(uav_faehig(28)); // R8G8B8A8_UNORM
        assert!(uav_faehig(41)); // R32_FLOAT
        assert!(uav_faehig(88)); // B8G8R8A8_UNORM
    }

    /// Two descriptions that differ in a word that says what the texture is
    /// are two rescues; the ones that only differ in filler are one.
    #[test]
    fn a_rescue_is_one_per_address_and_shape() {
        let a = placed(1024, 1024, 28);
        let mut b = a;
        b[13] = 0xdead;
        assert_eq!(schluessel(0x1000, &a), schluessel(0x1000, &b));
        assert_ne!(schluessel(0x1000, &a), schluessel(0x2000, &a));
        let mut c = a;
        c[6] = 512;
        assert_ne!(schluessel(0x1000, &a), schluessel(0x1000, &c));
        let mut d = a;
        d[8] = 98;
        assert_ne!(schluessel(0x1000, &a), schluessel(0x1000, &d));
    }

    /// Without the switch nothing is rescued (the null view stays, the 15
    /// warnings stay). The switch's default is off.
    #[test]
    fn the_rescue_is_off_by_default() {
        assert!(!on());
    }
}
