//! (Neptune) Where the title's thread that presents spends its frames, and
//! what the title's other threads spend in a few of our calls; and where our
//! thread that prepares submissions stands when it does not work. Counters
//! only, always on (two clock reads a call).
//!
//! For the frames that grow by 25-40 ms when the camera turns while what the
//! frame line names does not (run sam1: the card's clock "nothing of ours
//! queued" 18 ms a frame standing, 24-40 turning, of it "while the title had
//! not submitted" 1 ms standing, 3-16 turning; 85-160 ms a frame in the
//! world's first minute, standing or not). The card's clock says only that
//! our submitting thread was not working: these say whether the title gave
//! it nothing (and what the title's thread was in meanwhile) or it stood at
//! something in the line (lists still being translated, a fence, a memory
//! value).

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// A call of ours the title's threads spend time in.
#[derive(Clone, Copy)]
pub enum Part {
    /// `ExecuteCommandLists`.
    Submit = 0,
    /// A queue's `Signal` or `Wait`.
    QueueSync = 1,
    /// `Present`.
    Present = 2,
    /// The frame-pacing wait (`WaitFrameEventX`).
    FramePace = 3,
    /// `XMemMapPhysicalPages` and its scatter form.
    Mapping = 4,
    /// A queue's `CopyPageMappingsBatchX` (its mapping calls with it).
    PageCopies = 5,
    /// A fence waited for without an event.
    FenceBlock = 6,
    /// A first use waiting for its host pipeline (`pipeline::make`).
    PipelineWait = 7,
}

const PARTS: usize = 8;

/// By part, of the thread that presents [0] and of the title's other threads
/// (and ours, for pipeline waits) [1]: microseconds (less those of parts
/// inside it) and calls, since the last line.
static US: [[AtomicU64; PARTS]; 2] = [const { [const { AtomicU64::new(0) }; PARTS] }; 2];
static CALLS: [[AtomicU64; PARTS]; 2] = [const { [const { AtomicU64::new(0) }; PARTS] }; 2];
/// Fence events asked for that the fence had not reached, [presenter, others].
static EVENTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The thread that presented last ([`me`]).
static PRESENTER: AtomicUsize = AtomicUsize::new(0);

/// Parts inside parts on one thread at most that take their time out of the
/// part around them.
const DEPTH: usize = 8;

thread_local! {
    static ME: u8 = const { 0 };
    static LEVEL: Cell<usize> = const { Cell::new(0) };
    /// By level: microseconds of the parts inside the one at that level.
    static INNER: Cell<[u64; DEPTH]> = const { Cell::new([0; DEPTH]) };
}

/// This thread, as a number no other thread alive has.
fn me() -> usize {
    ME.with(|m| std::ptr::from_ref(m) as usize)
}

/// Whether this is the thread that presented last.
pub fn on_presenter() -> bool {
    PRESENTER.load(Relaxed) == me()
}

/// This thread presents.
pub(crate) fn presenting() {
    PRESENTER.store(me(), Relaxed);
}

/// A part under way, counted when dropped.
pub struct In {
    part: Part,
    began: Instant,
    level: usize,
}

/// `part` begins on this thread.
pub fn enter(part: Part) -> In {
    let level = LEVEL.with(|l| {
        let n = l.get();
        l.set(n + 1);
        n
    });
    if level < DEPTH {
        INNER.with(|c| {
            let mut inner = c.get();
            inner[level] = 0;
            c.set(inner);
        });
    }
    In { part, began: Instant::now(), level }
}

impl Drop for In {
    fn drop(&mut self) {
        let us = self.began.elapsed().as_micros() as u64;
        LEVEL.with(|l| l.set(self.level));
        let inner = INNER.with(|c| {
            let mut all = c.get();
            let inner = if self.level < DEPTH { all[self.level] } else { 0 };
            if let Some(outer) = self.level.checked_sub(1).filter(|&o| o < DEPTH) {
                all[outer] += us;
            }
            c.set(all);
            inner
        });
        let who = usize::from(!on_presenter());
        US[who][self.part as usize].fetch_add(us.saturating_sub(inner), Relaxed);
        CALLS[who][self.part as usize].fetch_add(1, Relaxed);
    }
}

/// A fence event was asked for that the fence has not reached.
pub(crate) fn event_asked() {
    EVENTS[usize::from(!on_presenter())].fetch_add(1, Relaxed);
}

/// Where our thread that prepares submissions stood, in microseconds since
/// the last line: with the line empty; at lists still being translated by
/// threads of ours; at a fence wait of a queue; at a memory value; at
/// something else.
pub(crate) static STOOD: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
pub(crate) const STOOD_EMPTY: usize = 0;
pub(crate) const STOOD_LISTS: usize = 1;
pub(crate) const STOOD_FENCE: usize = 2;
pub(crate) const STOOD_VALUE: usize = 3;
pub(crate) const STOOD_OTHER: usize = 4;

/// For the frame-rate line, every second: `frames` frames in `secs`.
pub(crate) fn line(frames: f64, secs: f64) {
    let us: [[u64; PARTS]; 2] = std::array::from_fn(|w| std::array::from_fn(|p| US[w][p].swap(0, Relaxed)));
    let calls: [[u64; PARTS]; 2] = std::array::from_fn(|w| std::array::from_fn(|p| CALLS[w][p].swap(0, Relaxed)));
    let events = [0, 1].map(|w| EVENTS[w].swap(0, Relaxed) as f64 / frames);
    let stood = [0, 1, 2, 3, 4].map(|i| STOOD[i].swap(0, Relaxed) as f64 / 1e3 / frames);
    let ms = |w: usize, p: Part| us[w][p as usize] as f64 / 1e3 / frames;
    let n = |w: usize, p: Part| calls[w][p as usize] as f64 / frames;
    let named: f64 = (0..PARTS).map(|p| us[0][p] as f64 / 1e3 / frames).sum();
    let rest = (secs * 1e3 / frames - named).max(0.0);
    tracing::info!(
        "the title's thread that presents, per frame: {:.1} ms submitting ({:.1} calls), {:.1} in queue signals and waits, \
         {:.1} at presents, {:.1} waiting for frames to begin, {:.1} in page-mapping calls ({:.1} calls), {:.1} in \
         CopyPageMappings ({:.1}), {:.1} in fence waits without an event, {:.1} waiting for pipelines; {:.1} fence events \
         asked for not reached yet; the rest {rest:.1} ms (its own work and waits); the title's other threads per frame: \
         page-mapping calls {:.1} ms ({:.1}), CopyPageMappings {:.1} ms ({:.1}), submitting {:.1} ms, fence waits without an \
         event {:.1} ms, {:.1} fence events not reached; pipelines waited for on all threads but that one {:.1} ms; our \
         thread that prepares submissions stood {:.1} ms with nothing from the title in the line, {:.1} at lists still being \
         translated, {:.1} at a queue's fence wait, {:.1} at a memory value, {:.1} at something else",
        ms(0, Part::Submit),
        n(0, Part::Submit),
        ms(0, Part::QueueSync),
        ms(0, Part::Present),
        ms(0, Part::FramePace),
        ms(0, Part::Mapping),
        n(0, Part::Mapping),
        ms(0, Part::PageCopies),
        n(0, Part::PageCopies),
        ms(0, Part::FenceBlock),
        ms(0, Part::PipelineWait),
        events[0],
        ms(1, Part::Mapping),
        n(1, Part::Mapping),
        ms(1, Part::PageCopies),
        n(1, Part::PageCopies),
        ms(1, Part::Submit),
        ms(1, Part::FenceBlock),
        events[1],
        ms(1, Part::PipelineWait),
        stood[STOOD_EMPTY],
        stood[STOOD_LISTS],
        stood[STOOD_FENCE],
        stood[STOOD_VALUE],
        stood[STOOD_OTHER],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_parts_leave_the_outer_part_only_its_own_time() {
        // Of both kinds of thread: another test may present meanwhile.
        let sum = |p: Part| US[0][p as usize].load(Relaxed) + US[1][p as usize].load(Relaxed);
        std::thread::spawn(move || {
            presenting();
            let before = sum(Part::PageCopies);
            let before_inner = sum(Part::Mapping);
            {
                let _outer = enter(Part::PageCopies);
                {
                    let _inner = enter(Part::Mapping);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            let outer = sum(Part::PageCopies) - before;
            let inner = sum(Part::Mapping) - before_inner;
            assert!(inner >= 20_000, "{inner}");
            assert!(outer < 10_000, "{outer}");
            assert_eq!(LEVEL.with(Cell::get), 0);
        })
        .join()
        .unwrap();
    }
}
