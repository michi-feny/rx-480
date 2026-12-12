//! Crash registers: the registers of the thread whose exception ends the
//! process, and the return addresses its stack holds, printed once
//! (`VICTORY_CRASH_REGISTERS=1`; diagnostics builds only, default OFF).
//!
//! The crash reporter ([`crate::crash`]) already names the exception and
//! unwinds with the images' unwind data. This adds what that walk cannot
//! show when it stops early (a stack that a fault left in the middle of a
//! frame, an image without unwind data): the raw registers, and the words
//! the stack holds at `rsp`, read straight from the thread's stack.
//!
//! Nothing here keeps the process alive: no handler is installed, no code
//! path is resumed, and the exception goes on to end the process as it
//! would have. The stack is only read, and only where it is committed and
//! readable.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_POINTERS};

/// Most lines one report writes (the task's limit); registers and the
/// eight stack words below fit in fewer.
pub(crate) const MOST_LINES: usize = 40;

/// Stack words read after `rsp` (all of them are read, at most eight are
/// printed).
const STACK_WORDS: usize = 8;

/// Whether the register report is on: `VICTORY_CRASH_REGISTERS` is `1`,
/// `on`, `true` or `yes`. Unset, empty and every other value leave it off,
/// so a run with and without it can be compared.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_CRASH_REGISTERS").is_ok_and(|v| asked(&v)))
}

/// Whether a switch value turns the report on.
fn asked(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "on" | "true" | "yes"
    )
}

/// Whether a report was already written: the unhandled exception is
/// reported once, and a fault while reporting must not report again.
static SAID: AtomicBool = AtomicBool::new(false);

/// Reports the registers of the exception that ends the process, once, and
/// appends the report to the crash log. Does nothing while the switch is
/// off or after the first report.
///
/// # Safety
/// `info` comes from the system, for an exception being dispatched: both
/// records it points at are readable for the duration of the call.
pub(crate) unsafe fn report(info: *const EXCEPTION_POINTERS) {
    if !on() || SAID.swap(true, Ordering::SeqCst) {
        return;
    }
    // SAFETY: the caller forwards the system's exception pointers.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let stack = stack_words(context.Rsp, STACK_WORDS);
    let text = format_report(
        record.ExceptionCode,
        record.ExceptionAddress as usize,
        context,
        &stack,
    );
    eprint!("{text}");
    crate::crash::append_to_log(&text);
}

/// The report's text: one line per register group, then what the stack
/// holds. At most [`MOST_LINES`] lines.
fn format_report(code: i32, at: usize, c: &CONTEXT, stack: &[u64]) -> String {
    let mut lines = vec![
        "VIctory: crash registers (the exception that ends the process)".to_owned(),
        format!(
            "  exception {:#010x} at {}",
            code as u32,
            crate::crash::locate(at)
        ),
        format!(
            "  rip {:#018x} rsp {:#018x} rbp {:#018x}",
            c.Rip, c.Rsp, c.Rbp
        ),
        format!(
            "  rax {:#018x} rbx {:#018x} rcx {:#018x} rdx {:#018x}",
            c.Rax, c.Rbx, c.Rcx, c.Rdx
        ),
        format!(
            "  rsi {:#018x} rdi {:#018x} r8  {:#018x} r9  {:#018x}",
            c.Rsi, c.Rdi, c.R8, c.R9
        ),
        format!(
            "  r10 {:#018x} r11 {:#018x} r12 {:#018x} r13 {:#018x}",
            c.R10, c.R11, c.R12, c.R13
        ),
        format!(
            "  r14 {:#018x} r15 {:#018x} eflags {:#010x}",
            c.R14, c.R15, c.EFlags
        ),
    ];
    for (i, word) in stack.iter().enumerate() {
        lines.push(format!(
            "  stack+{:#04x} {:#018x} {}",
            i * 8,
            word,
            crate::crash::locate(*word as usize)
        ));
    }
    lines.truncate(MOST_LINES);
    for line in &mut lines {
        line.push('\n');
    }
    lines.concat()
}

/// The `count` words at `rsp` and above that are committed, readable
/// memory, read in order: the faulting thread's stack, which the walk in
/// [`crate::crash`] reads too, so it is readable where the walk reached.
fn stack_words(rsp: u64, count: usize) -> Vec<u64> {
    let mut words = Vec::with_capacity(count);
    for i in 0..count {
        let at = rsp.wrapping_add((i * 8) as u64);
        if !readable(at) {
            break;
        }
        // SAFETY: `readable` says the qword at `at` is committed, readable
        // memory of this process; nothing is written through it.
        words.push(unsafe { (at as *const u64).read_unaligned() });
    }
    words
}

/// Whether the qword at `at` may be read: committed, and not a guard or
/// no-access page (reading those would raise a second exception inside the
/// report).
fn readable(at: u64) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };
    // SAFETY: a zeroed MEMORY_BASIC_INFORMATION is valid.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: reads the address space's bookkeeping, not `at` itself.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    if n == 0 || info.State != MEM_COMMIT || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }
    // The qword must end in the same region.
    let end = info.BaseAddress as u64 + info.RegionSize as u64;
    at.checked_add(8).is_some_and(|last| last <= end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> CONTEXT {
        // SAFETY: a zeroed CONTEXT is a valid register set.
        let mut c: CONTEXT = unsafe { std::mem::zeroed() };
        c.Rip = 0x1400_0100;
        c.Rsp = 0x10_0000;
        c.Rbp = 0x10_0010;
        c.Rax = 1;
        c.Rbx = 2;
        c.R15 = 0xff;
        c
    }

    #[test]
    fn a_report_names_every_register_and_the_exception() {
        let stack = [0x1400_0200_u64, 0x1400_0300];
        let text = format_report(0xc000_0005_u32 as i32, 0x1400_0100, &context(), &stack);
        for what in ["exception 0xc0000005", "rip", "rsp", "rbp", "rax", "rbx", "r15", "stack+0x00"]
        {
            assert!(text.contains(what), "{what} missing in:\n{text}");
        }
        assert!(text.contains("r15 0x00000000000000ff"), "{text}");
        assert_eq!(text.lines().count(), 7 + stack.len());
    }

    #[test]
    fn a_report_stays_inside_its_line_limit() {
        let stack: Vec<u64> = (0..64).collect();
        let text = format_report(0, 0, &context(), &stack);
        assert!(text.lines().count() <= MOST_LINES, "{text}");
        // Every line is complete: the report is not cut mid-line.
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn the_stack_is_only_read_where_it_is_readable() {
        // The null page is free, so nothing is read there.
        assert!(stack_words(0, 8).is_empty());
        // Our own stack is committed and readable: words of it come back.
        let local = 0u64;
        let rsp = &raw const local as u64;
        assert_eq!(stack_words(rsp, 1), vec![0]);
    }

    #[test]
    fn only_an_explicit_yes_turns_the_report_on() {
        for yes in ["1", "on", "ON", "true", " yes "] {
            assert!(asked(yes), "{yes}");
        }
        for no in ["", "0", "off", "false", "no", "2"] {
            assert!(!asked(no), "{no}");
        }
    }
}
