//! N21 — the two pipeline creation methods `0x1c8` and `0x218`.
//!
//! The title calls both as `(this, description, interface id, out)` for an
//! `ID3D12PipelineState` and, on failure, goes without that pipeline, silently
//! (16,384 calls on `0x1c8` and 2,048 on `0x218` in run 212123, 29 warnings).
//! This module reads what a description holds, checks it, and — behind a
//! switch, off by default — hands the subobjects to the stream path the device
//! already has for method `0x2b0` ([`crate::pipeline::create_stream_of`]).
//!
//! A description is **word 0: a header** (a fixed global address the title
//! writes counters into), then records 16 bytes apart, the list ending at a
//! record whose first word is zero; a record is `(address, size)`.
//!
//! The two slots' record widths are not the same in every log. On `0x1c8` the
//! pairs read without trouble (`groessen=[388,188,448,208,384,752]`,
//! `ARCHIV/review/2026-11-30/strom.md` §2). On `0x218` some runs show pairs
//! whose addresses chain (`p + len = next p`; run 131621: `(0x904b148e0,
//! 0x1c), (0x904b148fc, 0x14), …`) and others show 48-byte records whose first
//! two words are the constants 28 and 20 (`strom.md` §2). Reading one width
//! where the other was meant is the expensive mistake this module exists to
//! stop: it yields `28`, `20`, 38 GB and 1.5 TB as "sizes" and 24,310
//! descriptions, 24,308 of them unreadable. Both widths are read here, the one
//! whose blobs are plausible **and** lie in memory is taken (read as pairs, a
//! 48-byte record offers 28 and the two lengths as addresses, and neither low
//! address is mapped), and the log says which (`breite=2` or `breite=6`).
//! Where neither passes, or both equally, the description is refused with its
//! ground — never passed on.
//!
//! A blob's first dword is `type << 16 | size` (container type 3 on `0x1c8`,
//! 0xd on `0x218`); after it come the subobjects. A first dword that says
//! something else (`0x4005` was seen — a tag, not a type) is refused and its
//! dword is logged: that is the number the next measurement needs.
//!
//! No switch: one `OnceLock` load, no read, no allocation, and the answer is
//! the old one (`E_NOTIMPL`) — only the ground is now in the log.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{E_INVALIDARG, HRESULT, Iid, This};

/// The most records a description may hold (a real one has 28 at most, and the
/// pair width's old walk stopped at 64 because its width was wrong).
pub(crate) const MOST: usize = 64;
/// The largest blob a description may name: a subobject description is far
/// smaller, so a bigger "size" proves the record width wrong.
pub(crate) const BIGGEST: usize = 1 << 20;
/// The largest stream that is still a pipeline (the blobs seen hold 48-752
/// bytes; a megabyte of subobjects is no pipeline).
const LONGEST: usize = 4 << 20;
/// Words of the wider record.
const WIDE: usize = 6;
/// The words a description is read as, room for both widths' records.
const WORDS: usize = 1 + WIDE * MOST;

/// A blob a description names: where it lies and how long it says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blob {
    pub(crate) at: usize,
    pub(crate) len: usize,
}

impl Blob {
    /// Whether a record could be a blob at all: a size in 8 bytes to 1 MiB and
    /// a multiple of 4 (every size in the logs is). This is the check that
    /// tells the two record widths apart.
    pub(crate) fn plausible(&self) -> bool {
        self.at != 0 && self.len >= 8 && self.len <= BIGGEST && self.len.is_multiple_of(4)
    }
}

/// The container type a blob starts with, per slot: `type << 16 | size` names
/// 3 on `0x1c8` and 0xd on `0x218`.
pub(crate) fn container(slot: usize) -> u32 {
    if slot == 0x218 { 0xd } else { 3 }
}

/// Whether a slot's descriptions are built (`VICTORY_STROM_1C8` for `0x1c8`,
/// `VICTORY_STROM_NEW` for `0x218`). Default OFF; in the resting state this is
/// one `OnceLock` load.
pub(crate) fn build_on(slot: usize) -> bool {
    static ON: [OnceLock<bool>; 2] = [const { OnceLock::new() }; 2];
    let which = usize::from(slot == 0x218);
    *ON[which].get_or_init(|| {
        let name = if which == 1 {
            "VICTORY_STROM_NEW"
        } else {
            "VICTORY_STROM_1C8"
        };
        let on = std::env::var_os(name).is_some_and(|v| {
            let v = v.to_string_lossy();
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        });
        eprintln!(
            "hier bin ich: STROM slot={slot:#x} schalter={name} an={} (Vorgabe aus: die Beschreibung wird nur gelesen)",
            u8::from(on)
        );
        on
    })
}

/// The 16-byte records of a description: `(pointer, size)`, two adjacent 8-byte
/// words, the list ending at a zero pointer.
pub(crate) fn records_1c8(words: &[u64]) -> Vec<Blob> {
    let mut blobs = Vec::new();
    for i in 0..MOST {
        let (Some(&at), Some(&len)) = (words.get(1 + 2 * i), words.get(2 + 2 * i)) else {
            break;
        };
        if at == 0 {
            break;
        }
        blobs.push(Blob {
            at: at as usize,
            len: len as usize,
        });
    }
    blobs
}

/// The 48-byte records of a description: six words each, the first two the
/// run's constants 28 and 20, then `len_a`, `len_b`, the GPU address and the
/// CPU pointer the two blobs lie at (`CPU`, then `CPU + len_a`).
pub(crate) fn records_218(words: &[u64]) -> Vec<Blob> {
    let mut blobs = Vec::new();
    for i in 0..MOST {
        let at = 1 + WIDE * i;
        let (Some(&cpu), Some(&len_a), Some(&len_b)) =
            (words.get(at + 5), words.get(at + 2), words.get(at + 3))
        else {
            break;
        };
        if cpu == 0 && len_a == 0 && len_b == 0 {
            break;
        }
        let (cpu, len_a) = (cpu as usize, len_a as usize);
        blobs.push(Blob {
            at: cpu,
            len: len_a,
        });
        blobs.push(Blob {
            at: cpu.wrapping_add(len_a),
            len: len_b as usize,
        });
    }
    blobs
}

/// The number of a list of blobs that could be one: a plausible size **and**
/// a readable first dword at the address. This is what tells the two record
/// widths apart — read as pairs, a 48-byte record offers `28` and the two
/// lengths as addresses, and neither low address is in memory.
fn here(blobs: &[Blob], peek: &impl Fn(usize, &mut [u8]) -> bool) -> usize {
    blobs
        .iter()
        .filter(|b| b.plausible() && peek(b.at, &mut [0u8; 4]))
        .count()
}

/// What a description came to.
#[derive(Debug)]
pub(crate) struct Built {
    /// The subobjects, one stream for [`crate::pipeline::create_stream_of`].
    pub(crate) stream: Vec<u8>,
    /// The record width that was taken (2 or 6).
    pub(crate) width: usize,
    /// How many blobs the records named.
    pub(crate) blobs: usize,
    /// How many of them passed the head check and went into the stream.
    pub(crate) taken: usize,
    /// The first dwords seen, as hex, for the log.
    pub(crate) heads: Vec<String>,
}

/// Reads the description at `desc` and assembles what it holds. `Ok` is the
/// stream; `Err` is the ground, for the log.
pub(crate) fn assemble(desc: usize, slot: usize) -> Result<Built, String> {
    if desc == 0 {
        return Err("beschreibung-null".into());
    }
    let mut bytes = [0u8; 8 * WORDS];
    if !read(desc, &mut bytes) {
        return Err("beschreibung-unlesbar".into());
    }
    let words: Vec<u64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(*c))
        .collect();
    assemble_from(&words, slot, |at, into| read(at, into))
}

/// [`assemble`] on words already read, with the reader as an argument — so a
/// test can hand it a description without title memory.
pub(crate) fn assemble_from(
    words: &[u64],
    slot: usize,
    peek: impl Fn(usize, &mut [u8]) -> bool,
) -> Result<Built, String> {
    let pairs = records_1c8(words);
    let records = records_218(words);
    let (pairs_ok, records_ok) = (here(&pairs, &peek), here(&records, &peek));
    let (width, blobs) = if pairs_ok != records_ok {
        if pairs_ok > records_ok {
            (2, pairs)
        } else {
            (6, records)
        }
    } else if pairs_ok == 0 && pairs.is_empty() != records.is_empty() {
        // Nothing could be read at all: the reading that at least named
        // records is the one whose ground is worth logging.
        if pairs.is_empty() { (6, records) } else { (2, pairs) }
    } else {
        return Err(format!(
            "breite-unklar leser2={pairs_ok} leser6={records_ok} von {} saetzen",
            words.len().saturating_sub(1)
        ));
    };
    if blobs.is_empty() {
        return Err(format!("keine-saetze breite={width}"));
    }
    let mut built = Built {
        stream: Vec::new(),
        width,
        blobs: blobs.len(),
        taken: 0,
        heads: Vec::new(),
    };
    let mut ground = String::new();
    let mut unreadable = 0usize;
    for blob in &blobs {
        if !blob.plausible() {
            continue;
        }
        let mut whole = vec![0u8; blob.len];
        if !peek(blob.at, &mut whole) {
            unreadable += 1;
            ground = format!("blob-unlesbar bei={:#x} groesse={}", blob.at, blob.len);
            continue;
        }
        let head = u32::from_le_bytes(whole[..4].try_into().unwrap_or([0; 4]));
        if built.heads.len() < MOST {
            built.heads.push(format!("{head:#x}"));
        }
        let (kind, size) = ((head >> 16) as usize, (head & 0xffff) as usize);
        // The head says what the blob is and how long: `type << 16 | size`. A
        // head that says neither (0x4005 was seen) is a tag, and nothing here
        // guesses what follows it.
        if kind as u32 != container(slot) || size != blob.len.min(0xffff) {
            ground = format!(
                "kopf-passt-nicht kopf={head:#x} typ={kind} erwartet={:#x} laenge={} kopf-laenge={size}",
                container(slot),
                blob.len
            );
            continue;
        }
        // The head is the container's, the subobjects follow it.
        built.stream.extend_from_slice(&whole[4..]);
        let pad = (8 - built.stream.len() % 8) % 8;
        built.stream.resize(built.stream.len() + pad, 0);
        built.taken += 1;
        if built.stream.len() > LONGEST {
            return Err(format!("strom-zu-gross bytes={}", built.stream.len()));
        }
    }
    if built.taken == 0 {
        return Err(format!(
            "kein-blob-angenehm breite={width} saetze={} unlesbar={unreadable} {ground} kopf=[{}]",
            built.blobs,
            built.heads.join(",")
        ));
    }
    parse(&built.stream)?;
    Ok(built)
}

/// Walks a stream of subobjects the way the stream path does: every kind must
/// be one it knows (so its length is not a guess), and the stream must hold at
/// least one shader — a pipeline without one is nothing to build.
pub(crate) fn parse(stream: &[u8]) -> Result<usize, String> {
    let mut at = 0;
    let mut shaders = 0usize;
    while at + 8 <= stream.len() {
        let kind = u32::from_le_bytes(stream[at..at + 4].try_into().unwrap_or([0; 4]));
        let Some((size, stage)) = crate::pipeline::subobject_of(kind) else {
            return Err(format!(
                "unterobjekt-unbekannt bei={at} typ={kind:#x} strom={}",
                stream.len()
            ));
        };
        if at + size > stream.len() {
            return Err(format!(
                "unterobjekt-abgeschnitten bei={at} typ={kind:#x} groesse={size} strom={}",
                stream.len()
            ));
        }
        shaders += usize::from(stage.is_some());
        at += size;
    }
    if shaders == 0 {
        return Err(format!("kein-shader strom={}", stream.len()));
    }
    Ok(shaders)
}

/// One title call to `0x1c8`/`0x218`, from `crate::device`. `None` means the
/// device's own answer (`E_NOTIMPL`) stands, unchanged; `Some(hr)` is the
/// answer after a build attempt.
pub(crate) fn on_call(
    slot: usize,
    device: This,
    desc: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> Option<HRESULT> {
    static BUILT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    static REFUSED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    let which = usize::from(slot == 0x218);
    if !build_on(slot) {
        if may_log() {
            eprintln!(
                "hier bin ich: STROM slot={slot:#x} grund=schalter-aus bau=0 (VICTORY_STROM_1C8=1 bzw. VICTORY_STROM_NEW=1 baut)"
            );
        }
        return None;
    }
    if desc.is_null() {
        eprintln!("hier bin ich: STROM slot={slot:#x} grund=beschreibung-null");
        return Some(E_INVALIDARG);
    }
    let built = match assemble(desc as usize, slot) {
        Ok(built) => built,
        Err(ground) => {
            let refused = REFUSED[which].fetch_add(1, Ordering::Relaxed) + 1;
            eprintln!(
                "hier bin ich: STROM slot={slot:#x} grund={ground} verworfen={refused} gebaut={}",
                BUILT[which].load(Ordering::Relaxed)
            );
            return Some(crate::object::E_NOTIMPL);
        }
    };
    if may_log() {
        eprintln!(
            "hier bin ich: STROM slot={slot:#x} breite={} saetze={} angenommen={} shader={} bytes={} kopf=[{}]",
            built.width,
            built.blobs,
            built.taken,
            parse(&built.stream).unwrap_or_default(),
            built.stream.len(),
            built.heads.join(",")
        );
    }
    let answer = crate::pipeline::create_stream_of(device, &built.stream, iid, out);
    BUILT[which].fetch_add(1, Ordering::Relaxed);
    eprintln!(
        "hier bin ich: STROM gebaut slot={slot:#x} breite={} bytes={} hr={answer:#010x}",
        built.width,
        built.stream.len()
    );
    Some(answer)
}

/// Milliseconds since this process started (the log's own clock).
fn now_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Whether a line may be written now: at most one a second (twelve in ten
/// seconds, rule 4), the first call of a run always.
fn may_log() -> bool {
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    let now = now_ms() + 1;
    loop {
        let last = LAST.load(Ordering::Relaxed);
        if last != u64::MAX && now.saturating_sub(last) < 1000 {
            return false;
        }
        if LAST
            .compare_exchange_weak(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return true;
        }
    }
}

/// Reads title memory at `at` into `into`; false where a page is not there.
#[cfg(windows)]
fn read(at: usize, into: &mut [u8]) -> bool {
    crate::host::read_into(at as *const u8, into)
}

#[cfg(not(windows))]
fn read(_: usize, _: &mut [u8]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A description in words: the header, then the given record words, then a
    /// zero word pair (its end).
    fn description(records: &[u64]) -> Vec<u64> {
        let mut words = vec![0x176b3b176b0];
        words.extend_from_slice(records);
        words.extend_from_slice(&[0, 0, 0, 0]);
        words
    }

    /// A blob: its container head and `len - 4` bytes of subobjects, padded to
    /// the length the head names.
    fn blob(slot: usize, len: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; len];
        let head = (container(slot) << 16) | len as u32;
        bytes[..4].copy_from_slice(&head.to_le_bytes());
        for (i, b) in bytes[4..].iter_mut().enumerate() {
            *b = (i % 251) as u8 + 1;
        }
        bytes
    }

    /// A memory the reader can serve blobs from (it owns them, so no borrow
    /// outlives the call).
    fn memory(blobs: Vec<(usize, Vec<u8>)>) -> impl Fn(usize, &mut [u8]) -> bool {
        move |at, into| {
            let Some((_, bytes)) = blobs.iter().find(|(start, _)| *start == at) else {
                return false;
            };
            if into.len() > bytes.len() {
                return false;
            }
            into.copy_from_slice(&bytes[..into.len()]);
            true
        }
    }

    /// The words of a stream of shader subobjects: a vertex shader (kind 1) and
    /// a pixel shader (kind 2), each 24 bytes.
    fn shaders() -> Vec<u8> {
        let mut stream = Vec::new();
        for kind in [1u32, 2] {
            stream.extend_from_slice(&kind.to_le_bytes());
            stream.extend_from_slice(&[0u8; 20]);
        }
        stream
    }

    /// A blob holding exactly [`shaders`] behind its head (52 bytes: a 4-byte
    /// head and 48 bytes of subobjects, no padding).
    fn shader_blob(slot: usize) -> Vec<u8> {
        let mut stream = blob(slot, 52);
        stream[4..].copy_from_slice(&shaders());
        stream
    }

    #[test]
    fn the_pair_reader_stops_at_a_zero_pointer() {
        let words = description(&[0x1000, 0x184, 0x2000, 0xbc, 0, 0]);
        let blobs = records_1c8(&words);
        assert_eq!(
            blobs,
            [
                Blob {
                    at: 0x1000,
                    len: 0x184
                },
                Blob {
                    at: 0x2000,
                    len: 0xbc
                }
            ]
        );
        // The words of run 131621's first 0x1c8 call.
        let words = description(&[
            0x904b18814, 0x184, 0x904b18998, 0xbc, 0x948a27300, 0x200, 0x904b18a54, 0xd0,
            0x948a27500, 0x200, 0x904b18b24, 0xb0,
        ]);
        assert_eq!(records_1c8(&words).len(), 6);
        assert!(records_1c8(&words).iter().all(Blob::plausible));
    }

    #[test]
    fn the_wide_reader_reads_six_words_and_two_blobs() {
        // storm.md §2: 28, 20, len_a, len_b, GPU address, CPU pointer.
        let words = description(&[28, 20, 0x200, 0x158, 0x9072977c0, 0x15db9ef6020]);
        let blobs = records_218(&words);
        assert_eq!(
            blobs,
            [
                Blob {
                    at: 0x15db9ef6020,
                    len: 0x200
                },
                Blob {
                    at: 0x15db9ef6020 + 0x200,
                    len: 0x158
                }
            ]
        );
    }

    #[test]
    fn wide_records_are_read_as_records_and_not_as_pairs() {
        // storm.md §2's trap: the pair reader gets 28 and the two lengths as
        // addresses, and 38 GB and 1.5 TB as the "sizes" behind them.
        let slot = 0x218;
        let words = description(&[28, 20, 52, 52, 0x9072977c0, 0x15db9ef6020]);
        let pairs = records_1c8(&words);
        assert_eq!(pairs[0], Blob { at: 28, len: 20 });
        // Its size looks plausible, which is why the size alone cannot decide;
        // the address it names (28) is the part that is not in memory.
        assert!(pairs[0].plausible());
        assert_eq!(here(&pairs, &memory(vec![])), 0);
        let first = shader_blob(slot);
        let second = shader_blob(slot);
        let peek = memory(vec![
            (0x15db9ef6020, first),
            (0x15db9ef6020 + 52, second),
        ]);
        assert_eq!(here(&pairs, &peek), 0);
        assert_eq!(here(&records_218(&words), &peek), 2);
        // And the description is built from the wide reading.
        let built = assemble_from(&words, slot, peek).expect("two wide records");
        assert_eq!(built.width, 6);
        assert_eq!((built.blobs, built.taken), (2, 2));
    }

    #[test]
    fn a_pair_description_is_built_into_one_stream() {
        let slot = 0x1c8;
        let first = shader_blob(slot);
        let second = shader_blob(slot);
        let words = description(&[0x1000, 0x34, 0x2000, 0x34, 0, 0]);
        let peek = memory(vec![(0x1000, first), (0x2000, second)]);
        let built = assemble_from(&words, slot, peek).expect("two checked blobs");
        assert_eq!(built.width, 2);
        assert_eq!((built.blobs, built.taken), (2, 2));
        assert_eq!(built.stream.len(), 96);
        // Two subobjects a blob (vertex and pixel), so four in the stream.
        assert_eq!(parse(&built.stream), Ok(4));
        assert_eq!(built.heads, ["0x30034", "0x30034"]);
    }

    #[test]
    fn a_head_that_is_not_a_type_is_refused_with_its_dword() {
        // The dword that stopped the earlier walk: 0x4005D808, a tag.
        let slot = 0x218;
        let mut stream = blob(slot, 0x184);
        stream[..4].copy_from_slice(&0x4005_D808u32.to_le_bytes());
        let words = description(&[0x1000, 0x184, 0, 0]);
        let peek = memory(vec![(0x1000, stream)]);
        let ground = assemble_from(&words, slot, peek).unwrap_err();
        assert!(ground.contains("kopf-passt-nicht"), "{ground}");
        assert!(ground.contains("0x4005d808"), "{ground}");
    }

    #[test]
    fn a_head_whose_length_does_not_fit_the_record_is_refused() {
        let slot = 0x1c8;
        let mut stream = blob(slot, 0x184);
        // A head of the right type but naming another length.
        let head = (container(slot) << 16) | 0x100u32;
        stream[..4].copy_from_slice(&head.to_le_bytes());
        let words = description(&[0x1000, 0x184, 0, 0]);
        let peek = memory(vec![(0x1000, stream)]);
        let ground = assemble_from(&words, slot, peek).unwrap_err();
        assert!(ground.contains("kopf-laenge=256"), "{ground}");
    }

    #[test]
    fn a_blob_that_is_not_there_is_refused_not_guessed() {
        let slot = 0x1c8;
        let words = description(&[0x1000, 0x38, 0, 0]);
        let peek = memory(vec![]);
        let ground = assemble_from(&words, slot, peek).unwrap_err();
        assert!(ground.contains("blob-unlesbar bei=0x1000"), "{ground}");
    }

    #[test]
    fn a_stream_without_a_shader_is_no_pipeline() {
        // A stream of the known non-shader types 9 and 13 (8 bytes, no stage)
        // only: 60 bytes, a head and seven of them, no padding.
        let slot = 0x1c8;
        let mut stream = vec![0u8; 60];
        let head = (container(slot) << 16) | 60u32;
        stream[..4].copy_from_slice(&head.to_le_bytes());
        for (i, at) in (4..60).step_by(8).enumerate() {
            let kind = if i == 0 { 9u32 } else { 13 };
            stream[at..at + 4].copy_from_slice(&kind.to_le_bytes());
        }
        let words = description(&[0x1000, 60, 0, 0]);
        let peek = memory(vec![(0x1000, stream)]);
        let ground = assemble_from(&words, slot, peek).unwrap_err();
        assert!(ground.contains("kein-shader"), "{ground}");
    }

    #[test]
    fn a_stream_of_an_unknown_subobject_is_refused_at_its_offset() {
        let slot = 0x1c8;
        let mut stream = vec![7u8; 0x38];
        let head = (container(slot) << 16) | 0x38u32;
        stream[..4].copy_from_slice(&head.to_le_bytes());
        // Kind 1 is a 24-byte vertex shader, so offset 4+24 = 28 comes next.
        stream[4..8].copy_from_slice(&1u32.to_le_bytes());
        stream[28..32].copy_from_slice(&0x9999u32.to_le_bytes());
        let words = description(&[0x1000, 0x38, 0, 0]);
        let peek = memory(vec![(0x1000, stream)]);
        let ground = assemble_from(&words, slot, peek).unwrap_err();
        assert!(ground.contains("unterobjekt-unbekannt bei=24"), "{ground}");
    }

    #[test]
    fn an_ambiguous_width_is_refused_with_both_counts() {
        // Equal plausible counts on both readings: nothing is picked.
        let words = description(&[0, 0]);
        let ground = assemble_from(&words, 0x218, memory(vec![])).unwrap_err();
        assert!(ground.contains("breite-unklar leser2=0 leser6=0"), "{ground}");
    }

    #[test]
    fn the_switches_are_off_without_their_variable() {
        // Both are unset here (cargo test inherits no VICTORY_STROM_*), and the
        // resting state must not build anything.
        assert!(!build_on(0x1c8));
        assert!(!build_on(0x218));
        // The default answer for a call is the device's own: no build.
        assert!(
            on_call(
                0x1c8,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut()
            )
            .is_none()
        );
    }

    #[test]
    fn the_container_types_are_the_ones_the_slots_name() {
        assert_eq!(container(0x1c8), 3);
        assert_eq!(container(0x218), 0xd);
    }
}
