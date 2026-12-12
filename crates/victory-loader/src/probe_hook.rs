//! A tiny hook that records what the title's `GPU Loc Sig` probe polls.
//!
//! The probe sits in a loop (`+0x23cefe0`):
//!
//! ```text
//! +0x23cf0ef  48 8b 4e 28    mov rcx, [rsi+0x28]     ; the handle it polls
//! +0x23cf0f3  e8 .. .. ..    call +0x5441be0         ; non-blocking wait
//! +0x23cf0f8  84 c0          test al, al
//! +0x23cf0fa  75 0a          jne  +0x23cf106         ; done
//! ```
//!
//! `VICTORY_PROBE_HOOK=1` redirects those nine bytes through a stub of ours
//! that loads and records the polled pointer, calls the original function,
//! records its answer, and jumps back without changing `rax`.
//!
//! SAFETY: the site's bytes are checked first, so another build of the title
//! is left alone; the stub lives in a page of our own.

#![cfg(windows)]

use std::sync::atomic::{AtomicU64, Ordering};

/// The last handle the probe polled (0 before the first hit).
pub static SEEN: AtomicU64 = AtomicU64::new(0);

/// How often the probe ran.
pub static HITS: AtomicU64 = AtomicU64::new(0);

/// Where the stub writes what it saw: inside the page we allocated, so it is
/// mapped by construction (a static's absolute address in the stub was wrong
/// and crashed a run).
static RECORD: AtomicU64 = AtomicU64::new(0);

/// The bytes of `mov rcx, [rsi+0x28]; call rel32` that the hook replaces.
const SITE: usize = 0x23cf0ef;
const SITE_BYTES: [u8; 4] = [0x48, 0x8b, 0x4e, 0x28];

/// Where the original code resumes, relative to the image base.
const BACK: usize = 0x23cf0f8;
/// The function the probe calls, relative to the image base.
const POLL: usize = 0x5441be0;

/// Installs the hook if `VICTORY_PROBE_HOOK=1`.
///
/// # Safety
/// The image of `size` bytes at `base` is mapped and no thread runs its code
/// yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize) {
    if !std::env::var_os("VICTORY_PROBE_HOOK").is_some_and(|v| v == "1") {
        return;
    }
    if SITE + 9 > size || POLL >= size {
        tracing::warn!("probe hook: the site is outside the image");
        return;
    }
    // SAFETY: inside the image, checked above.
    let there = unsafe { std::slice::from_raw_parts((base + SITE) as *const u8, 9) };
    if there[..4] != SITE_BYTES || there[4] != 0xe8 {
        tracing::warn!("probe hook: another build of the title (its bytes differ) - left alone");
        return;
    }
    // The call in the original code has the same origin as the one in the
    // stub, so its displacement is taken from the title itself.
    let call_at = base + SITE + 4;
    let original_call = i32::from_le_bytes([there[5], there[6], there[7], there[8]]);
    let poll = (call_at + 5).wrapping_add(original_call as usize);
    if poll != base + POLL {
        tracing::warn!(
            poll = format_args!("{poll:#x}"),
            "probe hook: the probe calls something else than expected - left alone"
        );
        return;
    }
    // SAFETY: our own page, executable, for the stub - placed within the two
    // gigabytes a 32-bit jump can reach from the site, or the redirect below
    // would land nowhere (a run crashed exactly there).
    let site = base + SITE;
    let mut page = std::ptr::null_mut();
    for step in [0x0100_0000usize, 0x0200_0000, 0x0400_0000, 0x0800_0000, 0x1000_0000] {
        for hint in [site.wrapping_add(step), site.wrapping_sub(step)] {
            // SAFETY: a hint address we ask for; Windows may say no.
            let tried = unsafe {
                windows_sys::Win32::System::Memory::VirtualAlloc(
                    hint as *const _,
                    4096,
                    windows_sys::Win32::System::Memory::MEM_COMMIT
                        | windows_sys::Win32::System::Memory::MEM_RESERVE,
                    windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE,
                )
            };
            if tried.is_null() {
                continue;
            }
            let at = tried as usize;
            if i32::try_from(at as isize - (site + 5) as isize).is_ok() {
                page = tried;
                break;
            }
            // SAFETY: ours, and it is the wrong place: give it back.
            unsafe {
                windows_sys::Win32::System::Memory::VirtualFree(tried, 0, 0x8000);
            }
        }
        if !page.is_null() {
            break;
        }
    }
    if page.is_null() {
        tracing::warn!("probe hook: no page for the stub");
        return;
    }
    let stub = page as usize;
    // The record lives at the end of the same page: handle, then a hit count.
    let record = (stub + 2048) as u64;
    RECORD.store(record, Ordering::Relaxed);
    let mut code: Vec<u8> = Vec::new();
    // Everything uses r11 only: rax carries the poll's answer.
    let mut load_r11 = |code: &mut Vec<u8>, value: u64| {
        code.extend_from_slice(&[0x49, 0xbb]);
        code.extend_from_slice(&value.to_le_bytes());
    };
    // `mov rcx, [rsi+0x28]` FIRST - that is the pointer the probe polls; the
    // stub recorded the previous rcx, which was not it at all.
    code.extend_from_slice(&[0x48, 0x8b, 0x4e, 0x28]);
    // mov [r11], rcx     - the object the probe polls
    load_r11(&mut code, record);
    code.extend_from_slice(&[0x49, 0x89, 0x0b]);
    // inc qword [r11]    - how often this run was called
    load_r11(&mut code, record + 8);
    code.extend_from_slice(&[0x49, 0xff, 0x03]);
    // mov qword [r11], 1 - the marker the list trace starts on
    load_r11(&mut code, std::ptr::from_ref(&victory_core::probe::FLAG) as usize as u64);
    code.extend_from_slice(&[0x49, 0xc7, 0x03, 0x01, 0x00, 0x00, 0x00]);
    // inc qword [r11]    - the shared hit count, so the trace can wait for the
    // probe that runs beside the mesh work and not the one at startup
    load_r11(&mut code, std::ptr::from_ref(&victory_core::probe::HITS) as usize as u64);
    code.extend_from_slice(&[0x49, 0xff, 0x03]);
    // call the probe's own poll
    let call_here = stub + code.len();
    let rel = (base + POLL) as isize - (call_here + 5) as isize;
    code.push(0xe8);
    code.extend_from_slice(&(rel as i32).to_le_bytes());
    // mov [r11], rax - capture the poll's answer without changing rax or flags.
    load_r11(&mut code, record + 16);
    code.extend_from_slice(&[0x49, 0x89, 0x03]);
    // mov r11, <back>; jmp r11 - rax keeps the answer
    load_r11(&mut code, (base + BACK) as u64);
    code.extend_from_slice(&[0x41, 0xff, 0xe3]);
    // SAFETY: our page, and the stub fits in it.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len()) };
    // The jump from the title's site to the stub, and the bytes it displaces.
    let mut patched = vec![0xe9];
    let jmp_here = base + SITE;
    let rel = stub as isize - (jmp_here + 5) as isize;
    patched.extend_from_slice(&(rel as i32).to_le_bytes());
    patched.extend_from_slice(&[0x90, 0x90, 0x90, 0x90]);
    let mut old = 0;
    // SAFETY: the title's code page, made writable for this and put back;
    // nothing runs it yet.
    unsafe {
        if windows_sys::Win32::System::Memory::VirtualProtect(
            (base + SITE) as *const _,
            patched.len(),
            windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            tracing::warn!("probe hook: Windows would not make the site writable");
            return;
        }
        std::ptr::copy_nonoverlapping(patched.as_ptr(), (base + SITE) as *mut u8, patched.len());
        windows_sys::Win32::System::Memory::VirtualProtect(
            (base + SITE) as *const _,
            patched.len(),
            old,
            &mut old,
        );
        windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            (base + SITE) as *const _,
            patched.len(),
        );
    }
    tracing::info!(
        stub = format_args!("{stub:#x}"),
        "probe hook: the probe's poll now records the handle it waits for"
    );
    println!("probe hook: the GPU Loc Sig probe's handle is being recorded");
    // A thread of ours says what came in, so a run that stalls reports it.
    std::thread::spawn(|| {
        let mut said = (0, u64::MAX);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let record = RECORD.load(Ordering::Relaxed) as *const u64;
            if record.is_null() {
                continue;
            }
            // SAFETY: our own page, which the stub writes.
            let (seen, hits, answer) = unsafe { (record.read(), record.add(1).read(), record.add(2).read()) };
            if seen != 0 && (seen, answer) != said {
                said = (seen, answer);
                // What is at that address? A read of our own process, so a
                // bad address answers with an error instead of a fault.
                let mut bytes = [0u8; 64];
                let mut got = 0usize;
                // SAFETY: our own process; the call copies or fails.
                let ok = unsafe {
                    windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
                        windows_sys::Win32::System::Threading::GetCurrentProcess(),
                        seen as *const _,
                        bytes.as_mut_ptr().cast(),
                        bytes.len(),
                        &mut got,
                    )
                } != 0;
                let words: Vec<String> = if ok {
                    bytes[..got.min(64)]
                        .chunks_exact(8)
                        .map(|c| format!("{:#x}", u64::from_le_bytes(c.try_into().unwrap())))
                        .collect()
                } else {
                    Vec::new()
                };
                tracing::info!(
                    handle = format_args!("{seen:#x}"),
                    hits,
                    answer = format_args!("{answer:#x}"),
                    read = ok,
                    ?words,
                    "probe hook: the probe polls this object"
                );
            }
        }
    });
}
