//! F153aa: what the removal report says about the hanging submission.
//!
//! The finished run died with `0x887A0006` while the fence bookkeeping was
//! even (`abgeschickt=155568 fertig=155568 offen=0`) and the removal data
//! said "none" - so the work that hung is in the lists, not in the queue's
//! arithmetic. Three answers, each on its own line:
//!
//! * `WEG liste=… befehle=… programme=[…]` - the last 24 closed lists with
//!   their command counts and the programs they used (the report named three);
//! * `DRED knoten n=… […]` - the breadcrumb node list with its contexts, which
//!   only exists when breadcrumbs were enabled **and** read (in
//!   `host::removal_data`);
//! * `WEG op …` - every dispatch and copy of the last closed list with its
//!   group counts and target, so an out-of-bounds write can be seen.
//!
//! The counts come from the operation ring (`VICTORY_LAST_OPS=1`, which the
//! standard set turns on); without it the ring is empty and the lines say so.
use std::collections::VecDeque;
use std::sync::Mutex;

/// Lists kept for the removal report.
const KEPT: usize = 24;

/// One closed list: our own sequence number, the list's address, its command
/// count and the programs it used (`programm:count`, most used first).
struct Closed {
    number: u64,
    address: usize,
    commands: usize,
    programs: String,
}

static RING: Mutex<VecDeque<Closed>> = Mutex::new(VecDeque::new());
static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A list just closed: keep its shape for the removal report.
pub(crate) fn closed(address: usize, ops: &[crate::last_ops::Op]) {
    let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let mut seen: Vec<(String, usize)> = Vec::new();
    for op in ops {
        match seen.iter_mut().find(|(name, _)| *name == op.program) {
            Some((_, count)) => *count += 1,
            None => seen.push((op.program.clone(), 1)),
        }
    }
    seen.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let more = seen.len().saturating_sub(4);
    seen.truncate(4);
    let mut programs = seen
        .iter()
        .map(|(name, count)| format!("{name}:{count}"))
        .collect::<Vec<_>>()
        .join(",");
    if more > 0 {
        programs.push_str(&format!(",+{more}"));
    }
    let mut ring = RING.lock().unwrap_or_else(|e| e.into_inner());
    if ring.len() >= KEPT {
        ring.pop_front();
    }
    ring.push_back(Closed {
        number,
        address,
        commands: ops.len(),
        programs,
    });
}

/// The removal report: the closed lists (oldest first), then every dispatch
/// and copy of the last one.
pub(crate) fn dump() {
    let (closed, last) = {
        let ring = RING.lock().unwrap_or_else(|e| e.into_inner());
        let closed: Vec<(u64, usize, usize, String)> = ring
            .iter()
            .map(|c| (c.number, c.address, c.commands, c.programs.clone()))
            .collect();
        let last = ring.back().map(|c| (c.number, c.address));
        (closed, last)
    };
    if closed.is_empty() {
        eprintln!("hier bin ich: WEG listen=0 (kein Abschluss vor der Entfernung)");
        return;
    }
    for (number, address, commands, programs) in &closed {
        eprintln!(
            "hier bin ich: WEG liste=#{number} addr={address:#x} befehle={commands} programme=[{programs}]"
        );
    }
    let Some((number, address)) = last else {
        return;
    };
    let ops = crate::last_ops::last_of(address);
    let mut said = 0;
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op.kind, "dispatch" | "indirekt" | "kopie" | "mesh") {
            continue;
        }
        let numbers = match op.kind {
            "dispatch" | "mesh" => format!("gruppen={}.{}.{}", op.numbers[0], op.numbers[1], op.numbers[2]),
            _ => format!("zahlen={}.{}.{}", op.numbers[0], op.numbers[1], op.numbers[2]),
        };
        eprintln!(
            "hier bin ich: WEG op liste=#{number} addr={address:#x} i={i} art={} {numbers} ziel={} programm={}",
            op.kind,
            if op.target.is_empty() { "-" } else { &op.target },
            op.program
        );
        said += 1;
        if said >= 64 {
            eprintln!("hier bin ich: WEG ops gekappt bei=64 liste=#{number}");
            break;
        }
    }
    if said == 0 {
        eprintln!("hier bin ich: WEG ops liste=#{number} art=dispatch/kopie n=0 (Ring leer: VICTORY_LAST_OPS=1 fehlt?)");
    }
}
