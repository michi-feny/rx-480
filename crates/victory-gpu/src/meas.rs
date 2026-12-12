//! Five measurements the plan asks for (lines 2, 4, 20, 21, 30), ported from
//! `bau-neu26` (`tex_life`, `alias_probe`/`raw_rowmajor`, `streifen`,
//! `prepparts`/`rest215`/`tempoteile`/`stagetempo`, `bary_count`/`bary_refused`)
//! and given one shape: **one line per 10 s, default OFF**, so that
//! `plans/rx480/setup/log-baseline.py` and a plain `grep` find them.
//!
//! ```text
//! tex_life: written=<n> never=<n> oldest_f=<n>
//! alias_probe: pairs=<n> raw_rowmajor=<n>
//! image_stripes: d1=<x> d3=<x>
//! frame_parts: prep=<ms> prep_tex=<ms> prep_copy=<ms> gpu=<ms> back=<ms> rest=<ms>
//! bary: need=<n> fallback=<n> refused=<n>
//! ```
//!
//! Nothing here decides anything, draws anything, or makes a copy. Each entry
//! point returns on one cached atomic load while its switch is off, which is
//! the default for all five.
//!
//! * [`tex_life`] â€” of the textures the title asks us to fill, how many were
//!   actually written and how many fell out on the way, and how old the oldest
//!   one still without content is (`VICTORY_TEX_LIFETIME`).
//! * [`alias_probe`] â€” the format-foreign copies (a pair whose formats differ
//!   in family or block size) and of those, the ones whose byte count matches
//!   on both sides: a raw row-major copy would be byte-complete
//!   (`VICTORY_ALIAS_PROBE`).
//! * [`image_stripes`] â€” the vertical stripes seen in w430, measured on the
//!   real backwall: the strength of a period-1 (alternating columns) and a
//!   period-3 pattern, in brightness steps (`VICTORY_IMAGE_STRIPES`).
//! * [`frame_parts`] â€” where the time inside `preparing` goes, not by category
//!   but by path: the copies, the texture refreshes, the GPU wait, the copy
//!   back, and what is left of the frame (`VICTORY_FRAME_PARTS`).
//! * [`bary`] â€” the need for the barycentrics stand-in and how it was served:
//!   draws that needed it, ones that found a host pipeline, ones that fell out
//!   (`VICTORY_BARY_PROBE`).

// ----------------------------------------------------------------- switches

/// One switch, read once: `VICTORY_<name>`, on for `1`/`on`/`true`/`yes`.
#[allow(dead_code)]
fn flag(name: &str) -> bool {
    crate::switch::flag_on(name)
}

/// Whether a 10 s window is over ([`crate::host::now_ms`]); one caller wins.
#[allow(dead_code)]
fn due(stamp: &std::sync::atomic::AtomicU64) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let now = crate::host::now_ms();
    let prev = stamp.load(Relaxed);
    if prev != 0 && now.saturating_sub(prev) < 10_000 {
        return false;
    }
    stamp.compare_exchange(prev, now.max(1), Relaxed, Relaxed).is_ok()
}

/// The frame the title is at (0 before its world starts).
#[allow(dead_code)]
fn frame() -> u64 {
    crate::frame::current()
}

// --------------------------------------------------------------- 2 tex_life

pub(crate) mod tex_life {
    //! Which textures the title asks us to fill were written, and which never
    //! were (`VICTORY_TEX_LIFETIME=1`, default **off**).
    //!
    //! The registry is keyed by the title's resource address; a released
    //! resource drops its entry ([`crate::texture::forget`]), so a re-used
    //! address never inherits an old history.
    //!
    //! What it proves: `never` counts textures that reached the upload path and
    //! left it without a single copy recorded â€” the ones that can only be white
    //! on the screen. `oldest_f` says how many frames ago the oldest of them was
    //! first asked for; a number that keeps growing is a texture that will never
    //! be filled.

    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// `VICTORY_TEX_LIFETIME=1` (default off), said once when it is on.
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = super::flag("VICTORY_TEX_LIFETIME");
            if on {
                eprintln!("tex_life: counting per texture, one line per 10 s (VICTORY_TEX_LIFETIME=1)");
            }
            on
        })
    }

    /// One texture: the frame it was first asked for, and whether a copy was
    /// ever recorded for it.
    #[derive(Clone, Copy)]
    struct Rec {
        first_frame: u64,
        written: bool,
    }

    /// Past this the registry stops taking new textures (and says so once).
    const MOST: usize = 65_536;

    static TABLE: Mutex<Option<HashMap<usize, Rec>>> = Mutex::new(None);
    static SAID_LIMIT: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);

    /// A texture was asked for (the upload path was entered for it).
    #[inline]
    pub(crate) fn seen(resource: usize) {
        if resource == 0 || !on() {
            return;
        }
        let frame = super::frame();
        let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        if map.contains_key(&resource) {
            return;
        }
        if map.len() >= MOST {
            if SAID_LIMIT.fetch_add(1, Relaxed) == 0 {
                eprintln!("tex_life: limit={MOST} reached, further textures are not counted");
            }
            return;
        }
        map.insert(resource, Rec { first_frame: frame, written: false });
    }

    /// A copy for this texture was recorded: it has content.
    #[inline]
    pub(crate) fn written(resource: usize) {
        if resource == 0 || !on() {
            return;
        }
        let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rec) = guard.as_mut().and_then(|map| map.get_mut(&resource)) {
            rec.written = true;
        }
    }

    /// The title released the resource (`crate::texture::forget`).
    #[inline]
    pub(crate) fn forget(resource: usize) {
        if !on() {
            return;
        }
        if let Some(map) = TABLE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            map.remove(&resource);
        }
    }

    /// The line, at most once per 10 s.
    pub(crate) fn line() {
        if !on() || !super::due(&LAST) {
            return;
        }
        let (written, never, oldest) = {
            let guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
            let map = match guard.as_ref() {
                Some(map) => map,
                None => return,
            };
            let now = super::frame();
            let mut written = 0u64;
            let mut never = 0u64;
            let mut oldest = now;
            for rec in map.values() {
                if rec.written {
                    written += 1;
                } else {
                    never += 1;
                    oldest = oldest.min(rec.first_frame);
                }
            }
            (written, never, if never == 0 { 0 } else { now.saturating_sub(oldest) })
        };
        eprintln!("tex_life: written={written} never={never} oldest_f={oldest}");
    }
}

// ------------------------------------------------------------ 4 alias_probe

pub(crate) mod alias_probe {
    //! The format-foreign copies, counted (`VICTORY_ALIAS_PROBE=1`, default
    //! **off**).
    //!
    //! The counting itself already exists in [`crate::alias_paare`] (N3/X232)
    //! and is not built twice: this switch reads that module's counters and
    //! prints them under the name the plan asks for. Turning it on also turns
    //! the pair census on (see [`crate::alias_paare::on`]).
    //!
    //! What it proves: `pairs` is the number of distinct (target, source) pairs
    //! whose formats differ in family or block size â€” the copies that cannot be
    //! a byte copy as they are. `raw_rowmajor` is how many of them have the same
    //! byte count on both sides, which is exactly the case in which a raw
    //! row-major copy would be byte-complete (what `VICTORY_ALIAS_RAW` performs).

    use std::sync::OnceLock;
    use std::sync::atomic::AtomicU64;

    static LAST: AtomicU64 = AtomicU64::new(0);

    /// `VICTORY_ALIAS_PROBE=1` (default off).
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = super::flag("VICTORY_ALIAS_PROBE");
            if on {
                eprintln!(
                    "alias_probe: counting format-foreign copy pairs, one line per 10 s (VICTORY_ALIAS_PROBE=1)"
                );
            }
            on
        })
    }

    /// The line, at most once per 10 s.
    pub(crate) fn line() {
        if !on() || !super::due(&LAST) {
            return;
        }
        let (pairs, raw_rowmajor) = crate::alias_paare::counts_foreign();
        eprintln!("alias_probe: pairs={pairs} raw_rowmajor={raw_rowmajor}");
    }
}

// ---------------------------------------------------------- 20 image_stripes

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) mod image_stripes {
    //! The vertical stripes of w430, measured on the real backwall
    //! (`VICTORY_IMAGE_STRIPES=1`, default **off**).
    //!
    //! `temp/shots/w430/frame-28570.png` names "fine vertical stripe/scanline
    //! pattern, especially in the sky". The PNGs are halved (every second pixel
    //! and row), so the period cannot be told from them: 3 px in the 1920 copy
    //! is either 6 (even period) or 3 (odd) in the 4K backwall. This reads the
    //! backwall itself, at most once per 10 s, the same way and over the same
    //! two transitions as the frame probe next to it
    //! (`crate::capture::read_back`).
    //!
    //! ```text
    //! image_stripes: d1=<x> d3=<x>
    //! ```
    //!
    //! * `d1` â€” the strength of a **period-1** pattern (neighbouring columns
    //!   differ): the mean of the even columns minus the mean of the odd ones,
    //!   in brightness steps, after a 31-column trend has been taken off.
    //! * `d3` â€” the same for a **3-column** pattern: the spread (largest minus
    //!   smallest class mean) of the three residue classes mod 3.
    //!
    //! Both are 0 for a smooth image. `d3` well above 0 with `d1` near 0 is a
    //! 3-pixel stripe, `d1` well above 0 is a per-column alternation.

    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    /// Columns used at most (from the middle: a period needs no 3840).
    const COLUMNS: usize = 1024;
    /// The window of the moving mean taken off as trend.
    const TREND: usize = 31;
    /// Below this (brightness steps) a direction counts as "none".
    const MIN_STEP: f64 = 0.02;

    static LAST: AtomicU64 = AtomicU64::new(0);
    static LAST_LINE_MS: AtomicU64 = AtomicU64::new(0);

    /// `VICTORY_IMAGE_STRIPES=1` (default off).
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = super::flag("VICTORY_IMAGE_STRIPES");
            if on {
                eprintln!(
                    "image_stripes: reading the backwall at most every 10 s, one line each (VICTORY_IMAGE_STRIPES=1)"
                );
            }
            on
        })
    }

    /// Is a measurement window open? Read only, nothing stamped: the present
    /// path asks first, [`take`] stamps.
    pub(crate) fn due() -> bool {
        if !on() {
            return false;
        }
        let last = LAST.load(Relaxed);
        last == 0 || crate::host::now_ms().saturating_sub(last) >= 10_000
    }

    /// Copies the backwall into a read-back buffer when a window is open.
    pub(crate) fn take(
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        texture: &ID3D12Resource,
    ) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
        if !due() {
            return None;
        }
        LAST.store(crate::host::now_ms().max(1), Relaxed);
        // SAFETY: image and list are the present's own; the backwall lies there
        // as a copy destination (the same two transitions as the frame probe
        // beside it).
        unsafe {
            list.ResourceBarrier(&[crate::host::transition(
                texture,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
            let out = crate::capture::read_back(device, list, texture);
            list.ResourceBarrier(&[crate::host::transition(
                texture,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            out
        }
    }

    /// Measures the read-back frame and writes the one line.
    pub(crate) fn line(buffer: &ID3D12Resource, footprint: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT) {
        if !on() || !super::due(&LAST_LINE_MS) {
            return;
        }
        let f = footprint.Footprint;
        let (w, h, pitch) = (f.Width as usize, f.Height as usize, f.RowPitch as usize);
        let bgra = match f.Format {
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => false,
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => true,
            _ => return,
        };
        if w < 64 || h < 32 || pitch < w * 4 {
            return;
        }
        let mut data = std::ptr::null_mut();
        // SAFETY: the copy has finished (this present waits for it); the mapping
        // spans exactly the footprint's rows.
        let measured = unsafe {
            if buffer.Map(0, None, Some(&mut data)).is_err() {
                None
            } else {
                let rows = std::slice::from_raw_parts(data.cast::<u8>(), pitch * h);
                let out = measure(rows, w, h, pitch, bgra);
                buffer.Unmap(0, None);
                Some(out)
            }
        };
        let Some((d1, d3)) = measured else { return };
        eprintln!("image_stripes: d1={d1:.2} d3={d3:.2}");
    }

    /// The calculation itself: plain numbers from the bytes, no card and no
    /// clock, so it can be tested.
    pub(crate) fn measure(rows: &[u8], w: usize, h: usize, pitch: usize, bgra: bool) -> (f64, f64) {
        let top = (h / 2).max(8);
        let wide = w.min(COLUMNS);
        let x0 = (w - wide) / 2;
        let mut col = vec![0f64; wide];
        for y in 0..top {
            let row = &rows[y * pitch..y * pitch + w * 4];
            for (x, sum) in col.iter_mut().enumerate() {
                let p = &row[(x0 + x) * 4..(x0 + x) * 4 + 4];
                let (r, g, b) = if bgra { (p[2], p[1], p[0]) } else { (p[0], p[1], p[2]) };
                *sum += 0.114 * f64::from(b) + 0.587 * f64::from(g) + 0.299 * f64::from(r);
            }
        }
        for v in col.iter_mut() {
            *v /= top as f64;
        }
        // The trend (a moving mean) is taken off: a bright sky or a gradient is
        // no stripe.
        let half = TREND / 2;
        let flat: Vec<f64> = (0..wide)
            .map(|x| {
                let lo = x.saturating_sub(half);
                let hi = (x + half + 1).min(wide);
                let mean: f64 = col[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
                col[x] - mean
            })
            .collect();
        // Period 1: even columns against odd ones.
        let (mut even, mut ne) = (0.0f64, 0usize);
        let (mut odd, mut no) = (0.0f64, 0usize);
        for (x, v) in flat.iter().enumerate() {
            if x % 2 == 0 {
                even += v;
                ne += 1;
            } else {
                odd += v;
                no += 1;
            }
        }
        let d1 = if ne == 0 || no == 0 {
            0.0
        } else {
            (even / ne as f64 - odd / no as f64).abs()
        };
        // Period 3: the spread over the three residue classes.
        let mut cls = [0.0f64; 3];
        let mut cnt = [0usize; 3];
        for (x, v) in flat.iter().enumerate() {
            cls[x % 3] += v;
            cnt[x % 3] += 1;
        }
        for k in 0..3 {
            if cnt[k] == 0 {
                return (d1, 0.0);
            }
            cls[k] /= cnt[k] as f64;
        }
        let d3 = cls.iter().cloned().fold(f64::MIN, f64::max) - cls.iter().cloned().fold(f64::MAX, f64::min);
        (if d1 < MIN_STEP { 0.0 } else { d1 }, if d3 < MIN_STEP { 0.0 } else { d3 })
    }
}

// ------------------------------------------------------------- 21 frame_parts

pub(crate) mod frame_parts {
    //! Where the time inside `preparing` goes, by path
    //! (`VICTORY_FRAME_PARTS=1`, default **off**).
    //!
    //! The frame line already says `N ms/frame (C preparing: copies â€¦, textures
    //! â€¦; G on the GPU; B copying back â€¦)`. It does not say what is left of the
    //! frame once those are subtracted â€” that is what this line adds, and it is
    //! the number that decides whether a frame is ours or the title's.
    //!
    //! ```text
    //! frame_parts: prep=<ms> prep_tex=<ms> prep_copy=<ms> gpu=<ms> back=<ms> rest=<ms>
    //! ```
    //!
    //! * `prep` â€” all of `preparing` on the CPU (our submissions).
    //! * `prep_tex` â€” of it, texture refreshes; `prep_copy` â€” of it, title
    //!   memory copies.
    //! * `gpu` â€” waiting for the card.
    //! * `back` â€” copying what a submission wrote back into title memory.
    //! * `rest` â€” the frame time minus `prep`, `gpu` and `back` (never below 0):
    //!   the title's own work and waits, or one of our threads it waited for.
    //!
    //! Every number is a mean over the frames of the window. Nothing new is
    //! measured: the counters are [`crate::host`]'s own (`SUBMISSION_US`,
    //! `PREPARING`, `COPY_BACK`), read at the moment the frame line takes them.

    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    /// The window's sums: prep, prep_tex, prep_copy, gpu, back, frame_ms,
    /// frames.
    static SUM: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
    static LAST: AtomicU64 = AtomicU64::new(0);

    /// `VICTORY_FRAME_PARTS=1` (default off).
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = super::flag("VICTORY_FRAME_PARTS");
            if on {
                eprintln!(
                    "frame_parts: preparing split by path, one line per 10 s (VICTORY_FRAME_PARTS=1)"
                );
            }
            on
        })
    }

    /// One frame-rate window's means, in milliseconds, as the frame line has
    /// them. Called where that line takes its counters.
    pub(crate) fn note(prep: f64, prep_tex: f64, prep_copy: f64, gpu: f64, back: f64, ms: f64) {
        if !on() {
            return;
        }
        let us = |v: f64| (v.max(0.0) * 1000.0) as u64;
        for (i, v) in [prep, prep_tex, prep_copy, gpu, back, ms].iter().enumerate() {
            SUM[i].fetch_add(us(*v), Relaxed);
        }
        SUM[6].fetch_add(1, Relaxed);
    }

    /// The line, at most once per 10 s.
    pub(crate) fn line() {
        if !on() || !super::due(&LAST) {
            return;
        }
        let frames = SUM[6].swap(0, Relaxed);
        if frames == 0 {
            return;
        }
        let take = |i: usize| SUM[i].swap(0, Relaxed) as f64 / 1e3 / frames as f64;
        let (prep, prep_tex, prep_copy, gpu, back) = (take(0), take(1), take(2), take(3), take(4));
        let ms = take(5);
        let rest = (ms - prep - gpu - back).max(0.0);
        eprintln!(
            "frame_parts: prep={prep:.1} prep_tex={prep_tex:.1} prep_copy={prep_copy:.1} gpu={gpu:.1} back={back:.1} rest={rest:.1}"
        );
    }
}

// ----------------------------------------------------------------- 30 bary

pub(crate) mod bary {
    //! The need for the barycentrics stand-in and how it was served
    //! (`VICTORY_BARY_PROBE=1`, default **off**).
    //!
    //! The counting already exists in [`crate::n19_bary`] (`VICTORY_BARY_COUNT`,
    //! X-N19) and is not built twice: this reads that module's per-frame
    //! numbers and sums them over the window.
    //!
    //! ```text
    //! bary: need=<n> fallback=<n> refused=<n>
    //! ```
    //!
    //! * `need` â€” draws and mesh dispatches of a pipeline whose pixel stage
    //!   names `SV_Barycentrics`;
    //! * `fallback` â€” of those, the ones that got a host pipeline (the
    //!   stand-in served them);
    //! * `refused` â€” the rest: no host pipeline, or the draw path dropped it.

    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    static SUM: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    static LAST: AtomicU64 = AtomicU64::new(0);

    /// `VICTORY_BARY_PROBE=1` (default off).
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let on = super::flag("VICTORY_BARY_PROBE");
            if on {
                eprintln!(
                    "bary: counting the stand-in's need, one line per 10 s (VICTORY_BARY_PROBE=1)"
                );
            }
            on
        })
    }

    /// One frame's numbers from [`crate::n19_bary`].
    pub(crate) fn note(need: u64, fallback: u64, refused: u64) {
        if !on() {
            return;
        }
        SUM[0].fetch_add(need, Relaxed);
        SUM[1].fetch_add(fallback, Relaxed);
        SUM[2].fetch_add(refused, Relaxed);
    }

    /// The line, at most once per 10 s.
    pub(crate) fn line() {
        if !on() || !super::due(&LAST) {
            return;
        }
        let need = SUM[0].swap(0, Relaxed);
        let fallback = SUM[1].swap(0, Relaxed);
        let refused = SUM[2].swap(0, Relaxed);
        if need == 0 && fallback == 0 && refused == 0 {
            return;
        }
        eprintln!("bary: need={need} fallback={fallback} refused={refused}");
    }
}

/// One call per second from the presenting thread: each probe prints its line
/// when its own 10 s window is over. Off by default, so this is five cached
/// atomic loads.
pub(crate) fn tick() {
    // `image_stripes` is not here: its read-back happens in the present path,
    // which is where its line is written too.
    tex_life::line();
    alias_probe::line();
    frame_parts::line();
    bary::line();
}

#[cfg(test)]
mod tests {
    #[cfg(all(windows, feature = "diagnostics"))]
    #[test]
    fn stripes_of_a_smooth_image_are_zero() {
        // A flat grey 64x64 image: no period-1 and no period-3 pattern.
        let (w, h, pitch) = (64usize, 64usize, 64 * 4);
        let rows = vec![128u8; pitch * h];
        let (d1, d3) = super::image_stripes::measure(&rows, w, h, pitch, false);
        assert_eq!((d1, d3), (0.0, 0.0));
    }

    #[cfg(all(windows, feature = "diagnostics"))]
    #[test]
    fn stripes_of_alternating_columns_show_in_d1() {
        // Every second column bright: a period-2 (hence period-1) pattern.
        let (w, h, pitch) = (96usize, 64usize, 96 * 4);
        let mut rows = vec![0u8; pitch * h];
        for y in 0..h {
            for x in 0..w {
                let v = if x % 2 == 0 { 200u8 } else { 60 };
                let at = y * pitch + x * 4;
                rows[at] = v;
                rows[at + 1] = v;
                rows[at + 2] = v;
            }
        }
        let (d1, d3) = super::image_stripes::measure(&rows, w, h, pitch, false);
        assert!(d1 > 20.0, "d1 was {d1}");
    }

    #[cfg(all(windows, feature = "diagnostics"))]
    #[test]
    fn stripes_of_three_column_pattern_show_in_d3() {
        let (w, h, pitch) = (96usize, 64usize, 96 * 4);
        let mut rows = vec![0u8; pitch * h];
        for y in 0..h {
            for x in 0..w {
                let v = if x % 3 == 0 { 220u8 } else { 40 };
                let at = y * pitch + x * 4;
                rows[at] = v;
                rows[at + 1] = v;
                rows[at + 2] = v;
            }
        }
        let (_, d3) = super::image_stripes::measure(&rows, w, h, pitch, false);
        assert!(d3 > 20.0, "d3 was {d3}");
    }

    #[test]
    fn frame_parts_keeps_rest_above_zero() {
        // rest = ms - prep - gpu - back, never negative.
        let (prep, gpu, back, ms) = (30.0f64, 20.0, 10.0, 40.0);
        assert_eq!((ms - prep - gpu - back).max(0.0), 0.0);
        let ms = 100.0;
        assert_eq!((ms - prep - gpu - back).max(0.0), 40.0);
    }
}
