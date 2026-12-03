//! Frame profiler, off unless the `<ENV>_PROFILE` environment variable is set (then it
//! works in release builds too, which is where costs are worth measuring).
//!
//! Every `REPORT_EVERY` frames it prints the average time per frame spent in each timed stage,
//! next to how much CPU time the whole process really used in that stretch (from Windows).
//! If the stages add up to much less than the process time, the cost is somewhere untimed —
//! another thread, a driver, or a message handler.
//!
//! Off, each `timed` call costs one check of a cached bool.

use super::*;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

const REPORT_EVERY: u32 = 120;

thread_local! {
    static ON: bool = std::env::var_os(crate::brand::env("PROFILE")).is_some();
    /// Time per stage since the last report, in the order stages were first seen.
    static STAGES: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
    static FRAMES: Cell<u32> = const { Cell::new(0) };
    /// When the current stretch started: wall clock and process CPU time.
    static START: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
}

pub(crate) fn on() -> bool {
    ON.with(|on| *on)
}

/// `<ENV>_PROFILE=spin`: draw frames non-stop, as if animating — measures the cost of a
/// frame without anyone having to move the mouse (and compares runs fairly).
pub(super) fn spin() -> bool {
    thread_local! {
        static SPIN: bool = std::env::var_os(crate::brand::env("PROFILE")).is_some_and(|v| v == "spin");
    }
    SPIN.with(|s| *s)
}

/// Run `f`, adding how long it took to `stage`.
pub(crate) fn timed<T>(stage: &'static str, f: impl FnOnce() -> T) -> T {
    if !on() {
        return f();
    }
    let started = Instant::now();
    let result = f();
    add(stage, started.elapsed());
    result
}

pub(crate) fn add(stage: &'static str, took: Duration) {
    STAGES.with(|s| {
        let mut stages = s.borrow_mut();
        match stages.iter_mut().find(|(name, _)| *name == stage) {
            Some((_, total)) => *total += took,
            None => stages.push((stage, took)),
        }
    });
}

/// A frame was drawn; print the report every `REPORT_EVERY` frames.
pub(super) fn end_frame() {
    if !on() {
        return;
    }
    let now = (Instant::now(), process_cpu());
    let Some((wall0, cpu0)) = START.get() else {
        START.set(Some(now));
        return;
    };
    let frames = FRAMES.get() + 1;
    FRAMES.set(frames);
    if frames < REPORT_EVERY {
        return;
    }
    let (wall, cpu) = (now.0 - wall0, now.1.saturating_sub(cpu0));
    let per_frame = |d: Duration| d.as_secs_f64() * 1000.0 / frames as f64;
    let stages = STAGES.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let parts: Vec<String> = stages
        .iter()
        .map(|(name, d)| format!("{name} {:.2}", per_frame(*d)))
        .collect();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let share = cpu.as_secs_f64() / wall.as_secs_f64();
    eprintln!(
        "profile: {frames} frames in {:.0} ms ({:.0} fps) | ms/frame: {} | process CPU {:.2} ms/frame \
         = {:.0}% of one core = {:.1}% of all {cores}",
        wall.as_secs_f64() * 1000.0,
        frames as f64 / wall.as_secs_f64(),
        parts.join(", "),
        per_frame(cpu),
        share * 100.0,
        share * 100.0 / cores,
    );
    FRAMES.set(0);
    START.set(Some(now));
}

/// CPU time (user + kernel, all threads) this process has used so far.
fn process_cpu() -> Duration {
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe {
        let _ = GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        );
    }
    // FILETIME = 100 ns units split into two 32-bit halves.
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}
