//! (Neptune) Where the time of our own threads goes, a line a second per thread (or per
//! pool of like threads): the thread that prepares and sends the title's submissions
//! ("victory-submit", `crate::queue::behind`) first, then the thread that lands flights
//! ("victory-relay", `crate::host::relay`), the helper that gives landed lists back
//! ("victory-late-wait"), the threads that upload textures ahead of the lists ("uploads
//! ahead", `VICTORY_UPLOAD_AHEAD`), the thread of the heaps' records ("victory-heap-sync")
//! and the pools that take jobs from them ("victory-land", "victory-under", "victory-wide").
//! Every moment of a thread is counted in exactly one part, so the parts of a line add up to
//! its clock (times the threads of the line).
//!
//! A thread whose time is counted says so once ([`this_thread`]). It is always in some
//! part: [`enter`] makes a part the current one until the guard it returns is dropped, and
//! the part it left is current again; the time between two such changes goes to the part
//! that was current, and only to it (a part inside another is not counted in the outer
//! one). [`carve`] moves a span the caller timed itself from the current part to another,
//! where a guard per step would read the clock tens of thousands of times a frame. On a
//! thread that did not say so both do nothing.
//!
//! The clock is read twice per part per submission or so (some 60 submissions and a few
//! hundred parts a frame): well under 0.1 ms a frame. The line is printed by whoever counts
//! the frames; it charges every thread's current part up to that moment, so a thread that
//! has stood in one wait for seconds is counted as it stands.
//!
//! Ported from our tree's `crates/victory-gpu/src/linetime.rs` (commits aff9b1db, 893e6b84,
//! 10f28fd7, 1de84306, 91213799, 23670e4f, 7bc83ea0 of `Neptune`), with the parts
//! of this tree's submitting path: the line of the title's queues (`queue::behind`), the
//! relay, the steps done on the card (`VICTORY_CARD_STEPS`), the card copies' sends
//! (`VICTORY_SEND_OWN`), the snapshots taken beside, the heaps' records taken aside.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// The threads (or pools of threads) a line is printed for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Line {
    /// "victory-submit": prepares and sends the title's submissions.
    Submit,
    /// "victory-relay": lands flights (what their shaders wrote goes into title memory).
    Relay,
    /// "victory-late-wait": gives landed lists back, looks at what queues hold.
    Helper,
    /// "uploads ahead N" (`VICTORY_UPLOAD_AHEAD`): first uploads of textures picked by
    /// index, on a copy queue of their own.
    Ahead,
    /// "victory-heap-sync": the heaps' records copied by the title as bytes.
    HeapSync,
    /// "victory-land-N": the relay's helpers merging what was fetched.
    LandPool,
    /// "victory-under-N": jobs under the submitting thread (the steps done on the card's
    /// descriptor slots, and others).
    UnderPool,
    /// "victory-wide-N": a submission's refreshes, textures and fills spread over threads.
    WidePool,
}

/// The number of lines.
const LINES: usize = Line::WidePool as usize + 1;

/// The parts, in the order the lines name them. A part may be in several lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Part {
    /// What no other part names: the line's own bookkeeping (a thread's default).
    Lines,
    /// Nothing to do: waiting for work.
    Idle,
    /// The line stands at a submission whose lists are being translated (`VICTORY_THIN`).
    Translating,
    /// The line stands at a fence or a memory value not reached.
    Waits,
    /// Taking the host lists out of translated lists (`queue::behind`'s unfold, under the
    /// line's lock).
    Detach,
    /// A present: what no other part names (the present's copy, the swap chain).
    Present,
    /// A submission, what no other part names (the line of flights, the counts).
    Submission,
    /// Waiting for the submission lock.
    SubmitLock,
    /// The steps done on the card instead of a wait (`VICTORY_CARD_STEPS`): chosen, their
    /// list recorded, the slots pointed at it; and the cut behind a copy at its place.
    CardSteps,
    /// Waiting, before the submission goes to the card, for the descriptor slots of the steps
    /// done on the card made beside it (`VICTORY_CARD_STEPS_BESIDE`).
    CardSlotsWait,
    /// Looking whether flights must land first (`late_blocked`).
    Blocked,
    /// Waiting for the thread that lands flights (`relay_wait`).
    LandWait,
    /// Waiting for the card (a submission waited for, a settle without the relay).
    CardWait,
    /// Copying back here what flights wrote (a settle without the relay).
    CopyBack,
    /// The heaps' records: asking for a round (or the whole pass, without its thread).
    HeapBegin,
    /// The sweep of things let go (once a second).
    Sweep,
    /// Gathering the ranges of the submission's one asking (a walk over its steps).
    AskGather,
    /// The submission's one asking of the write watch (`VICTORY_ASK_ONCE`).
    AskOnce,
    /// Looking for title bytes under flights' shader writes (`stale_under_flights`).
    Stale,
    /// Refreshes in front of the steps (`refresh_front`, `refresh_ahead`).
    RefreshAhead,
    /// Going over the lists' steps, what no other part names.
    Steps,
    /// The title's buffer copies (`Step::Copy`).
    CopySteps,
    /// Fills of upload memory (`Step::Fill`, the batch's fills).
    Fills,
    /// Copies at their place in the lists (`Step::Placed`).
    Placed,
    /// Host copies brought up to date (the batch's flushes).
    Refresh,
    /// Steps of our own code (`Step::Run`, `Step::Host`).
    OurSteps,
    /// Snapshots of the ranges shaders write (`Step::GpuWrite`, `take_snapshots`).
    Snapshots,
    /// Texture refreshes (hash, detile) and the present planes' uploads.
    Textures,
    /// The lists' preludes (`HostList::prelude`).
    Preludes,
    /// What shaders may write declared (`picked::declare`, `declared_writes`).
    Declare,
    /// Card copies: the changed ranges taken (`shadow::card_dirty`).
    CardTake,
    /// Card copies: the bytes taken out of the CPU sides (`send::take`, `VICTORY_SEND_OWN`).
    CardSendTake,
    /// Card copies: the send's list recorded and sent.
    CardRecord,
    /// Card copies: what no other part names (the plan, the compare's list).
    CardCopies,
    /// Waiting for the snapshots taken beside (`beside::end`).
    SnapshotsWait,
    /// Waiting for the heaps' records (`SyncedHeaps` dropped).
    HeapWait,
    /// Slots that waited for a texture's host copy, made.
    MakeWaiting,
    /// `ExecuteCommandLists` and the fence signal after it.
    Execute,
    /// Host lists of landed flights reset and kept (`land`).
    LandLists,
    /// Waiting for the threads of `shadow::wide` to finish jobs shared with them.
    WideWait,
    /// Waiting for the threads of `land::each` / `each_under` to finish jobs shared with them.
    PoolWait,
    /// Waiting for the card to run the first flight of the line (the relay).
    RelayCard,
    /// A landing: the flights' declared ranges joined.
    LandBegin,
    /// A landing: which pieces to fetch.
    LandGather,
    /// A landing: the fetch recorded, sent and waited for.
    LandFetch,
    /// A landing: looking through copies in the PC's memory for what shaders wrote.
    LandScan,
    /// A landing: merging what was fetched.
    LandMergeCard,
    /// A landing: merging what the look found.
    LandMergeBack,
    /// A landing: the flights' ranges done with.
    LandDone,
    /// A landing: read-backs, lists given back, bottom-of-pipe writes and signals, what
    /// was let go dropped.
    LandTell,
    /// Looking at what queues hold (`queue::release_held`).
    Release,
    /// Uploads ahead: reading, hashing and detiling the textures.
    AheadRead,
    /// Uploads ahead: the copy list reset, recorded, closed.
    AheadRecord,
    /// Uploads ahead: sent and waited for on the copy queue.
    AheadCard,
    /// Uploads ahead: what waited for them told (slots shown).
    AheadFinish,
    /// A round of the heaps' records.
    HeapRound,
    /// A pool's job.
    Job,
}

/// The number of parts.
pub(crate) const PARTS: usize = Part::Job as usize + 1;

/// The parts' names, in their order (for the census's line and the tests).
const PART_NAMES: [&str; PARTS] = [
    "Lines", "Idle", "Translating", "Waits", "Detach", "Present", "Submission", "SubmitLock", "CardSteps", "CardSlotsWait", "Blocked",
    "LandWait", "CardWait", "CopyBack", "HeapBegin", "Sweep", "AskGather", "AskOnce", "Stale", "RefreshAhead", "Steps",
    "CopySteps", "Fills", "Placed", "Refresh", "OurSteps", "Snapshots", "Textures", "Preludes", "Declare", "CardTake",
    "CardSendTake", "CardRecord", "CardCopies", "SnapshotsWait", "HeapWait", "MakeWaiting", "Execute", "LandLists",
    "WideWait", "PoolWait", "RelayCard", "LandBegin", "LandGather", "LandFetch", "LandScan", "LandMergeCard",
    "LandMergeBack", "LandDone", "LandTell", "Release", "AheadRead", "AheadRecord", "AheadCard", "AheadFinish",
    "HeapRound", "Job",
];

/// What the lines say of each part.
const PART_TEXT: [&str; PARTS] = [
    "the rest (bookkeeping)",
    "idle",
    "standing at lists being translated",
    "standing at a fence or memory value",
    "taking host lists out of translated lists",
    "presents",
    "the rest of the submissions",
    "the submission lock",
    "steps given to the card planned",
    "waiting for the card steps' slots made beside",
    "the look whether flights must land",
    "waiting for the landing thread",
    "waiting for the card",
    "copying back here",
    "asking for the heaps' records",
    "the sweep",
    "gathering what to ask the write watch",
    "the one asking of the write watch",
    "the look for title bytes under flights' writes",
    "refreshes ahead of shader writes",
    "going over the steps",
    "title buffer copies",
    "fills of upload memory",
    "copies at their place",
    "refreshes of host copies",
    "our own steps",
    "snapshots of shader-written ranges",
    "textures",
    "the lists' preludes",
    "what shaders may write declared",
    "card copies: changed ranges taken",
    "card copies: bytes taken out of the CPU sides",
    "card copies: the send recorded and sent",
    "card copies: the rest (plans, the compare's list)",
    "waiting for the snapshots taken beside",
    "waiting for the heaps' records",
    "slots waiting for textures made",
    "ExecuteCommandLists and its signal",
    "landed host lists reset and given back",
    "waiting for shadow::wide's threads",
    "waiting for land::each's threads",
    "waiting for the card with nothing to land",
    "the flights' ranges joined",
    "which pieces to fetch",
    "the fetch recorded, sent and waited for",
    "looking through copies in the PC's memory",
    "merging what was fetched",
    "merging what the look found",
    "ranges done with",
    "read-backs, lists, the title told, objects dropped",
    "looking at what queues hold",
    "reading, hashing, detiling",
    "the copy list recorded",
    "the copy sent and waited for",
    "what waited for them told",
    "rounds",
    "jobs",
];

/// The parts each line other than [`Line::Submit`] prints, in order (one with no time in
/// the second is left out).
const LINE_PARTS: [&[Part]; LINES] = [
    &[],
    &[
        Part::Idle,
        Part::RelayCard,
        Part::LandBegin,
        Part::LandGather,
        Part::LandFetch,
        Part::LandScan,
        Part::LandMergeCard,
        Part::LandMergeBack,
        Part::PoolWait,
        Part::LandDone,
        Part::LandTell,
        Part::Lines,
    ],
    &[Part::Idle, Part::CardWait, Part::CopyBack, Part::LandLists, Part::Release, Part::Lines],
    &[Part::Idle, Part::AheadRead, Part::AheadRecord, Part::AheadCard, Part::AheadFinish, Part::Lines],
    &[Part::Idle, Part::HeapRound, Part::Lines],
    &[Part::Idle, Part::Job, Part::Lines],
    &[Part::Idle, Part::Job, Part::Lines],
    &[Part::Idle, Part::Job, Part::Lines],
];

/// What each line is called.
const LINE_TEXT: [&str; LINES] = [
    "the thread that prepares and sends submissions (victory-submit)",
    "the thread that lands flights (victory-relay, VICTORY_RELAY)",
    "the helper that gives landed lists back (victory-late-wait)",
    "the threads that upload textures ahead of the lists (uploads ahead, VICTORY_UPLOAD_AHEAD)",
    "the thread of the heaps' records (victory-heap-sync)",
    "the relay's landing helpers (victory-land, VICTORY_LAND)",
    "the helpers under the submitting thread (victory-under: VICTORY_CARD_STEPS's slots and more)",
    "the helpers of shadow::wide (victory-wide: refreshes, fills, textures)",
];

/// Nanoseconds by line and part since the lines were last printed.
static SPENT: [[AtomicU64; PARTS]; LINES] = [const { [const { AtomicU64::new(0) }; PARTS] }; LINES];

/// When the lines were last printed ([`now_ns`]).
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// A counted thread: its line, its part now, since when ([`now_ns`]) and the nanoseconds
/// carved out of that part since then. The thread changes them; the printer charges them
/// up to its moment too (the swaps make every span go to one of the two).
struct Slot {
    line: u8,
    part: AtomicU8,
    since: AtomicU64,
    carved: AtomicU64,
}

/// Every counted thread (they live as long as the process).
static SLOTS: Mutex<Vec<&'static Slot>> = Mutex::new(Vec::new());

thread_local! {
    static SLOT: std::cell::Cell<Option<&'static Slot>> = const { std::cell::Cell::new(None) };
    /// Whether a [`Driver`] span is open (one inside it adds its count, not its time).
    static IN_DRIVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn base() -> std::time::Instant {
    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *BASE.get_or_init(std::time::Instant::now)
}

fn now_ns() -> u64 {
    base().elapsed().as_nanos() as u64
}

fn slot() -> Option<&'static Slot> {
    SLOT.with(std::cell::Cell::get)
}

/// This thread's time is counted from now on, in `line`.
pub(crate) fn this_thread(line: Line) {
    if slot().is_some() {
        return;
    }
    let slot: &'static Slot = Box::leak(Box::new(Slot {
        line: line as u8,
        part: AtomicU8::new(Part::Lines as u8),
        since: AtomicU64::new(now_ns()),
        carved: AtomicU64::new(0),
    }));
    SLOTS.lock().unwrap_or_else(|e| e.into_inner()).push(slot);
    SLOT.set(Some(slot));
}

/// Whether this thread is the one that prepares and sends submissions.
pub(crate) fn here() -> bool {
    slot().is_some_and(|s| s.line == Line::Submit as u8)
}

/// The line this thread is counted in, if it is.
fn line_here() -> Option<usize> {
    slot().map(|s| usize::from(s.line))
}

/// The time of `slot` since its last change goes to its current part.
fn charge(slot: &Slot, now: u64) {
    let since = slot.since.swap(now, Relaxed);
    let carved = slot.carved.swap(0, Relaxed);
    let spent = now.saturating_sub(since).saturating_sub(carved);
    SPENT[usize::from(slot.line)][usize::from(slot.part.load(Relaxed))].fetch_add(spent, Relaxed);
}

/// The part that was current before [`enter`] (`u8::MAX`: not a counted thread).
pub(crate) struct In(u8);

/// `part` is current until the guard is dropped.
#[inline]
pub(crate) fn enter(part: Part) -> In {
    let Some(slot) = slot() else {
        return In(u8::MAX);
    };
    charge(slot, now_ns());
    In(slot.part.swap(part as u8, Relaxed))
}

impl Drop for In {
    #[inline]
    fn drop(&mut self) {
        if self.0 == u8::MAX {
            return;
        }
        if let Some(slot) = slot() {
            charge(slot, now_ns());
            slot.part.store(self.0, Relaxed);
        }
    }
}

/// `spent`, timed by the caller inside the current part, goes to `part` instead. The span
/// must hold no [`enter`] of its own.
#[inline]
pub(crate) fn carve(part: Part, spent: std::time::Duration) {
    let Some(slot) = slot() else {
        return;
    };
    let ns = spent.as_nanos() as u64;
    SPENT[usize::from(slot.line)][part as usize].fetch_add(ns, Relaxed);
    slot.carved.fetch_add(ns, Relaxed);
}

/// Since the last line: waits of the submitting thread at lists being translated, and the
/// longest's microseconds.
static TRANSLATION_WAITS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The submitting thread stood `micros` at lists being translated.
pub(crate) fn translation_waited(micros: u64) {
    TRANSLATION_WAITS[0].fetch_add(1, Relaxed);
    TRANSLATION_WAITS[1].fetch_max(micros, Relaxed);
}

/// Since the last line: submissions prepared by other threads than the submitting one
/// (`Host::execute` of a synchronous submission, a list of ours), and their nanoseconds.
static OTHERS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A submission prepared until the guard is dropped: on the submitting thread its part
/// ([`Part::Submission`]) and counts, on another its time ([`OTHERS`]).
pub(crate) struct Submitting(Option<std::time::Instant>, #[allow(dead_code)] In);

/// A submission of `lists` host lists begins.
pub(crate) fn submitting(lists: usize) -> Submitting {
    if here() {
        AROUND[A_SUBMISSIONS].fetch_add(1, Relaxed);
        AROUND[A_LISTS].fetch_add(lists as u64, Relaxed);
        return Submitting(None, enter(Part::Submission));
    }
    Submitting(Some(std::time::Instant::now()), enter(Part::Submission))
}

impl Drop for Submitting {
    fn drop(&mut self) {
        if let Some(began) = self.0 {
            OTHERS[0].fetch_add(1, Relaxed);
            OTHERS[1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
        }
    }
}

/// Since the last line, of the submitting thread: what [`AROUND_TEXT`] names.
static AROUND: [AtomicU64; AROUNDS] = [const { AtomicU64::new(0) }; AROUNDS];
/// Submissions prepared (`Host::submit`), their lists, parts of submissions joined into
/// them (`VICTORY_JOIN_PARTS`), cut in two for a copy at its place (`card_steps::cut_for`).
pub(crate) const A_SUBMISSIONS: usize = 0;
pub(crate) const A_LISTS: usize = 1;
pub(crate) const A_PARTS: usize = 2;
pub(crate) const A_CUTS: usize = 3;
/// The one asking: ranges, blocks of 1 MiB they touch.
pub(crate) const A_ASK_RANGES: usize = 4;
pub(crate) const A_ASK_BLOCKS: usize = 5;
/// The steps walked by kind: copies, fills, placed copies, refreshes, our own, ranges
/// shaders write, textures, planes; then the lists walked, the preludes recorded.
pub(crate) const A_STEPS: usize = 6;
pub(crate) const A_WALKED_LISTS: usize = 14;
pub(crate) const A_PRELUDES: usize = 15;
/// The batch's flushes of refreshes, and the copies they brought up to date.
pub(crate) const A_FLUSHES: usize = 16;
pub(crate) const A_FLUSHED: usize = 17;
/// The sweeps that ran.
pub(crate) const A_SWEEPS: usize = 18;
/// Submissions that found the card steps taking some of their steps.
pub(crate) const A_CARD_STEPS: usize = 19;
/// Landing-thread waits, and of them the ones for title memory read, under shader writes,
/// for lists in the air.
pub(crate) const A_LAND_WAITS: usize = 20;
/// Presents.
pub(crate) const A_PRESENTS: usize = 21;
/// (Neptune) Card copies sent up (`Host::card_before`): submissions that sent a list up,
/// copies sent to, ranges taken from them, of those joined into others across small gaps
/// (`VICTORY_CARD_SEND_JOIN`) and the gap bytes that went up with them; bytes sent; copies
/// recorded (`CopyBufferRegion`), words sent as pairs, the pairs' dispatches; hash passes
/// and their pieces after the sends; compare passes behind the lists.
pub(crate) const A_CARD_SENDS: usize = 22;
pub(crate) const A_CARD_COPIES: usize = 23;
pub(crate) const A_CARD_RANGES: usize = 24;
pub(crate) const A_CARD_JOINED: usize = 25;
pub(crate) const A_CARD_GAP_BYTES: usize = 26;
pub(crate) const A_CARD_BYTES: usize = 27;
pub(crate) const A_CARD_RUNS: usize = 28;
pub(crate) const A_CARD_WORDS: usize = 29;
pub(crate) const A_CARD_DISPATCHES: usize = 30;
pub(crate) const A_CARD_HASH_PASSES: usize = 31;
pub(crate) const A_CARD_HASH_PIECES: usize = 32;
pub(crate) const A_CARD_COMPARES: usize = 33;
/// (Neptune) Nanoseconds of the bytes taken out of the CPU sides (`send::take`): planning
/// where they go and the send memory, the pairs written (on `victory-under`), the runs
/// copied; and of the takes whose runs were copied on `shadow::wide`'s threads
/// (`VICTORY_SEND_WIDE_KB`), how many.
pub(crate) const A_CARD_NS_PLAN: usize = 34;
pub(crate) const A_CARD_NS_PAIRS: usize = 35;
pub(crate) const A_CARD_NS_COPY: usize = 36;
pub(crate) const A_CARD_WIDE: usize = 37;
/// (Neptune) Nanoseconds of the send's list recorded and closed, and of its own
/// `ExecuteCommandLists`; sends that went in front of the submission's lists instead
/// (`VICTORY_CARD_SEND_ONE_EXECUTE`); nanoseconds of the compare's list recorded.
pub(crate) const A_CARD_NS_RECORD: usize = 38;
pub(crate) const A_CARD_NS_EXECUTE: usize = 39;
pub(crate) const A_CARD_DEFERRED: usize = 40;
pub(crate) const A_CARD_NS_COMPARE: usize = 41;
/// (Neptune) The lists' preludes: nanoseconds of their barriers worked out (here, in the
/// order of the lists), and of their recording; preludes recorded on `victory-under`'s
/// threads (`VICTORY_PRELUDE_WIDE`).
pub(crate) const A_PRELUDE_NS_PLAN: usize = 42;
pub(crate) const A_PRELUDE_NS_RECORD: usize = 43;
pub(crate) const A_PRELUDE_WIDE: usize = 44;
const AROUNDS: usize = 45;

/// (Neptune) Adds the nanoseconds since `since` to the count `i` ([`AROUND`]) if this is the
/// submitting thread; the moment now, for the next span.
#[inline]
pub(crate) fn around_since(i: usize, since: std::time::Instant) -> std::time::Instant {
    let now = std::time::Instant::now();
    around(i, now.duration_since(since).as_nanos() as u64);
    now
}

/// Adds `n` to the count `i` ([`AROUND`]) if this is the submitting thread.
#[inline]
pub(crate) fn around(i: usize, n: u64) {
    if here() {
        AROUND[i].fetch_add(n, Relaxed);
    }
}

/// Since the last line: the planning of the steps done on the card (`VICTORY_CARD_STEPS`,
/// `host::card_steps`), nanoseconds by stage (the first twelve) and then counts, as
/// [`card_line`] names them. The stages lie inside [`Part::CardSteps`], but the wait for
/// victory-under (inside [`Part::PoolWait`]) and the wait before sending (in
/// [`Part::CardSlotsWait`]).
static CARD: [AtomicU64; CARDS] = [const { AtomicU64::new(0) }; CARDS];
/// Stages (the first twelve): waiting for the line's lock; the look whether anything is in
/// the way (what flights write taken, `blocked_by`, `copied_read`); the steps gathered
/// (`does_of`); the plan; what
/// holds their bytes (the writers, host copies, places, pages mapped); our list taken and
/// reset; its refreshes and writes declared; recorded and closed; the slots made on this
/// thread; waiting for victory-under to finish them; waiting before sending for slots made
/// beside; the rest (the steps taken noted).
pub(crate) const C_LOCK: usize = 0;
pub(crate) const C_CHECK: usize = 1;
pub(crate) const C_DOES: usize = 2;
pub(crate) const C_PLAN: usize = 3;
pub(crate) const C_HOLD: usize = 4;
pub(crate) const C_LIST: usize = 5;
pub(crate) const C_REFRESH: usize = 6;
pub(crate) const C_RECORD: usize = 7;
pub(crate) const C_SLOTS_HERE: usize = 8;
pub(crate) const C_SLOTS_WAIT: usize = 9;
pub(crate) const C_BESIDE_WAIT: usize = 10;
pub(crate) const C_REST: usize = 11;
/// Counts: submissions looked at; steps looked at; planned: fills into descriptor slots, fills
/// into buffers, buffer copies; places read and the copies recorded for them; submissions
/// refused and the steps of theirs that waited for flights instead; submissions with nothing
/// to plan; nanoseconds of slot making on all threads.
pub(crate) const N_CALLS: usize = 12;
pub(crate) const N_LOOKED: usize = 13;
pub(crate) const N_SLOTS: usize = 14;
pub(crate) const N_BUFFERS: usize = 15;
pub(crate) const N_COPIES: usize = 16;
pub(crate) const N_PLACES: usize = 17;
pub(crate) const N_RECORDED: usize = 18;
pub(crate) const N_REFUSED: usize = 19;
pub(crate) const N_FELL: usize = 20;
pub(crate) const N_NONE: usize = 21;
pub(crate) const N_SLOT_NS: usize = 22;
/// The look where to cut a submission behind a copy at its place (`card_steps::cut_for`,
/// `VICTORY_PLACED_ORDER`, inside [`Part::CardSteps`] too): nanoseconds, and how often.
pub(crate) const C_CUT: usize = 23;
pub(crate) const N_CUT_LOOKS: usize = 24;
const CARDS: usize = 25;

/// Adds `n` to [`CARD`]'s `i` (on any thread).
#[inline]
pub(crate) fn card(i: usize, n: u64) {
    CARD[i].fetch_add(n, Relaxed);
}

/// The time since `*mark` goes to stage `i` of [`CARD`]; `*mark` is now.
#[inline]
pub(crate) fn card_since(i: usize, mark: &mut std::time::Instant) {
    let now = std::time::Instant::now();
    CARD[i].fetch_add(now.duration_since(*mark).as_nanos() as u64, Relaxed);
    *mark = now;
}

/// The planning's line, if anything was planned or looked at.
fn card_line(frames: f64) {
    let c: Vec<f64> = CARD.iter().map(|c| c.swap(0, Relaxed) as f64).collect();
    if c[N_CALLS] == 0.0 && c[N_CUT_LOOKS] == 0.0 {
        return;
    }
    let ms = |i: usize| c[i] / 1e6 / frames;
    let n = |i: usize| c[i] / frames;
    let switch = |name: &str| std::env::var(name).unwrap_or_else(|_| "0".into());
    let slots = c[N_SLOTS];
    tracing::info!(
        "steps given to the card planned (VICTORY_CARD_STEPS={}; VICTORY_CARD_STEPS_LEAN={}, _JOIN={}, _BESIDE={}), PER FRAME: \
         {:.1} submissions looked at, {:.0} steps looked at; planned {:.0} fills into descriptor slots, {:.0} fills into \
         buffers, {:.1} buffer copies, read from {:.0} places in {:.0} copies recorded; {:.2} submissions refused, {:.0} \
         steps of theirs waited for flights instead; {:.1} with nothing to plan || ms in the stages: the line's lock {:.2}, \
         the look whether anything is in the way {:.2}, the steps gathered {:.2}, the plan {:.2}, what holds their bytes \
         {:.2}, our list taken and reset {:.2}, its refreshes and writes declared {:.2}, recorded and closed {:.2}, slots made \
         on this thread {:.2}, waiting for victory-under {:.2}, the rest {:.2} | waiting before sending for slots made \
         beside {:.2} | the look where to cut behind a copy at its place (VICTORY_PLACED_ORDER) {:.2} in {:.1} looks || \
         slot making on all threads {:.2} ms ({:.2} us a slot)",
        switch("VICTORY_CARD_STEPS"),
        switch("VICTORY_CARD_STEPS_LEAN"),
        switch("VICTORY_CARD_STEPS_JOIN"),
        switch("VICTORY_CARD_STEPS_BESIDE"),
        n(N_CALLS),
        n(N_LOOKED),
        n(N_SLOTS),
        n(N_BUFFERS),
        n(N_COPIES),
        n(N_PLACES),
        n(N_RECORDED),
        n(N_REFUSED),
        n(N_FELL),
        n(N_NONE),
        ms(C_LOCK),
        ms(C_CHECK),
        ms(C_DOES),
        ms(C_PLAN),
        ms(C_HOLD),
        ms(C_LIST),
        ms(C_REFRESH),
        ms(C_RECORD),
        ms(C_SLOTS_HERE),
        ms(C_SLOTS_WAIT),
        ms(C_REST),
        ms(C_BESIDE_WAIT),
        ms(C_CUT),
        n(N_CUT_LOOKS),
        ms(N_SLOT_NS),
        if slots > 0.0 { c[N_SLOT_NS] / 1e3 / slots } else { 0.0 },
    );
}

/// The steps of a list walked, by kind (see [`A_STEPS`]).
pub(crate) fn steps_walked(kinds: &[u64; 8]) {
    if here() {
        for (i, &n) in kinds.iter().enumerate() {
            if n != 0 {
                AROUND[A_STEPS + i].fetch_add(n, Relaxed);
            }
        }
    }
}

/// What the submission's one asking was given (`ranges`).
pub(crate) fn asked(ranges: &[(usize, usize)]) {
    if !here() {
        return;
    }
    let mut blocks: Vec<usize> = ranges.iter().filter(|r| r.0 < r.1).flat_map(|&(a, b)| (a >> 20)..=((b - 1) >> 20)).collect();
    blocks.sort_unstable();
    blocks.dedup();
    AROUND[A_ASK_RANGES].fetch_add(ranges.len() as u64, Relaxed);
    AROUND[A_ASK_BLOCKS].fetch_add(blocks.len() as u64, Relaxed);
}

/// Since the last line, per line: the write watch's kernel askings (`GetWriteWatch`), their
/// nanoseconds, and the pages they found written (counted inside the parts).
static KERNEL: [[AtomicU64; 3]; LINES] = [const { [const { AtomicU64::new(0) }; 3] }; LINES];

/// A kernel asking of the write watch on this thread took `ns` and found `pages` (timed
/// once, by `watch::kernel_written`, for its own cost line and for this one).
pub(crate) fn kernel_asked(ns: u64, pages: usize) {
    if let Some(line) = line_here() {
        KERNEL[line][0].fetch_add(1, Relaxed);
        KERNEL[line][1].fetch_add(ns, Relaxed);
        KERNEL[line][2].fetch_add(pages as u64, Relaxed);
    }
}

/// Whether this thread is counted (so a caller times a kernel asking only then).
pub(crate) fn counted() -> bool {
    slot().is_some()
}

/// (Neptune) Two parts of the submitting thread split into what they do, a line a second:
/// the refreshes ahead of shader writes (`Batch::refresh_front` / `refresh_ahead`) and the
/// look for title bytes under flights' writes (`stale_under_flights`). Their work runs on
/// the helpers too; a thread doing a job for one of them says so ([`at_site`]) so the
/// refresh's own counts ([`sub_here`]) go to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Site {
    /// Neither.
    None,
    /// The refreshes ahead of shader writes.
    Front,
    /// The look for title bytes under flights' writes.
    Stale,
}

const SITES: usize = 3;

/// The counts of a site, since the last line (ns where it says so).
/// Calls of the part, and copies' ranges it looked at, and their bytes.
pub(crate) const S_CALLS: usize = 0;
pub(crate) const S_SPANS: usize = 1;
pub(crate) const S_SPAN_BYTES: usize = 2;
/// Textures brought up to date with the refreshes.
pub(crate) const S_TEXTURES: usize = 3;
/// Ranges known to copy nothing without asking (`Shadow::nothing_new`).
pub(crate) const S_KNOWN: usize = 4;
/// Ranges refreshed (`Shadow::update`), and the bytes copied.
pub(crate) const S_UPDATES: usize = 5;
pub(crate) const S_COPIED: usize = 6;
/// Of those, bytes copied whole (memory not write-watched).
pub(crate) const S_WHOLE: usize = 7;
/// The steps walked to plan it, on the submitting thread (ns).
pub(crate) const S_PLAN_NS: usize = 8;
/// The write watch asked (`watch::writes`), times and ns, all threads.
pub(crate) const S_ASKS: usize = 9;
pub(crate) const S_ASK_NS: usize = 10;
/// Copying and comparing (ns, all threads; a job split for other threads counts its wait).
pub(crate) const S_COPY_NS: usize = 11;
/// Jobs (a range, a texture, a page) run on the submitting thread, and on others (ns).
pub(crate) const S_OWN_NS: usize = 12;
pub(crate) const S_HELPER_NS: usize = 13;
/// The longest single job (ns, the most).
pub(crate) const S_LONGEST_NS: usize = 14;
/// The submitting thread waiting for helpers inside it (ns).
pub(crate) const S_WAIT_NS: usize = 15;
/// Pages under flights' writes found stale, left alone as merged already
/// (`VICTORY_MERGE_ONCE`), read and compared; bytes read, bytes found changed.
pub(crate) const S_PAGES: usize = 16;
pub(crate) const S_PAGES_SKIPPED: usize = 17;
pub(crate) const S_PAGES_MERGED: usize = 18;
pub(crate) const S_READ: usize = 19;
pub(crate) const S_CHANGED: usize = 20;
/// The look found what made the flights land first (a settle).
pub(crate) const S_SETTLES: usize = 21;
/// Jobs spread over the helpers (calls), and their wall ns on the caller.
pub(crate) const S_SPREADS: usize = 22;
pub(crate) const S_SPREAD_NS: usize = 23;
/// Pieces of other jobs the submitting thread took while it waited (`VICTORY_WIDE_HELP`), ns.
pub(crate) const S_HELPED: usize = 24;
pub(crate) const S_HELPED_NS: usize = 25;
/// A copy's long stale runs cut for the helpers (`Shadow::take_all`), and the pieces.
pub(crate) const S_CUT: usize = 26;
pub(crate) const S_CUT_PIECES: usize = 27;
const SUBS: usize = 28;

static SUB: [[AtomicU64; SUBS]; SITES] = [const { [const { AtomicU64::new(0) }; SUBS] }; SITES];

thread_local! {
    /// The site whose job this thread runs ([`at_site`]).
    static SITE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// The site this thread works for until the guard is dropped.
pub(crate) struct AtSite(u8);

/// This thread works for `site` until the guard is dropped.
#[inline]
pub(crate) fn at_site(site: Site) -> AtSite {
    AtSite(SITE.replace(site as u8))
}

impl Drop for AtSite {
    #[inline]
    fn drop(&mut self) {
        SITE.set(self.0);
    }
}

/// The site this thread works for.
#[inline]
pub(crate) fn site() -> Site {
    match SITE.get() {
        1 => Site::Front,
        2 => Site::Stale,
        _ => Site::None,
    }
}

/// Adds `n` to the count `i` of `site`.
#[inline]
pub(crate) fn sub(site: Site, i: usize, n: u64) {
    if site != Site::None {
        SUB[site as usize][i].fetch_add(n, Relaxed);
    }
}

/// Adds `n` to the count `i` of the site this thread works for, if any.
#[inline]
pub(crate) fn sub_here(i: usize, n: u64) {
    sub(site(), i, n);
}

/// A job of `site` took `ns`: on this thread's count, and the longest.
#[inline]
pub(crate) fn sub_job(site: Site, ns: u64) {
    if site == Site::None {
        return;
    }
    let s = &SUB[site as usize];
    s[if here() { S_OWN_NS } else { S_HELPER_NS }].fetch_add(ns, Relaxed);
    s[S_LONGEST_NS].fetch_max(ns, Relaxed);
}

/// A job of a site, timed until it is dropped ([`sub_job`]).
pub(crate) struct Timed(pub(crate) Site, pub(crate) std::time::Instant);

impl Drop for Timed {
    #[inline]
    fn drop(&mut self) {
        sub_job(self.0, self.1.elapsed().as_nanos() as u64);
    }
}

/// The two sites' line, per frame.
fn sub_line(frames: f64) {
    let take = |site: Site| -> Vec<f64> { SUB[site as usize].iter().map(|a| a.swap(0, Relaxed) as f64).collect() };
    let (f, s) = (take(Site::Front), take(Site::Stale));
    let n = |v: &[f64], i: usize| v[i] / frames;
    let mb = |v: &[f64], i: usize| v[i] / frames / 1e6;
    let ms = |v: &[f64], i: usize| v[i] / frames / 1e6;
    tracing::info!(
        "refreshes ahead of shader writes, per frame: {:.1} calls, {:.0} copies' ranges ({:.1} MB), {:.0} textures; {:.0} \
         known unchanged without asking, {:.0} refreshed copying {:.2} MB ({:.2} MB of them whole, not write-watched); the \
         submitting thread planning (steps walked) {:.2} ms, its own share of the jobs {:.2} ms, waiting for helpers {:.2} \
         ms (pieces it took while waiting counted in it); the helpers' jobs {:.2} ms; all threads: the write watch asked {:.0} times {:.2} ms, copying {:.2} ms; the \
         longest single job {:.2} ms; {:.1} spreads over the helpers {:.2} ms of wall; copies' long runs cut for the helpers \
         {:.1} into {:.0} pieces; pieces taken by the submitting thread while it waited (VICTORY_WIDE_HELP) {:.1}, {:.2} ms \
         || the look for title bytes under flights' writes, per frame: {:.1} looks, {:.0} copies' ranges under pending \
         writes ({:.1} MB); planning (steps walked) {:.2} ms; the write watch asked {:.0} times {:.2} ms; {:.0} pages found \
         stale, {:.0} left alone as merged already (VICTORY_MERGE_ONCE), {:.0} read and compared: {:.2} MB read, {:.3} MB \
         found changed; comparing and putting in, the copy's locks taken, {:.2} ms (per page: the submitting thread {:.2} ms, the helpers {:.2} ms, the \
         longest page {:.3} ms); {:.1} spreads over victory-under {:.2} ms of wall; {:.2} settles of flights it caused",
        n(&f, S_CALLS),
        n(&f, S_SPANS),
        mb(&f, S_SPAN_BYTES),
        n(&f, S_TEXTURES),
        n(&f, S_KNOWN),
        n(&f, S_UPDATES),
        mb(&f, S_COPIED),
        mb(&f, S_WHOLE),
        ms(&f, S_PLAN_NS),
        ms(&f, S_OWN_NS),
        ms(&f, S_WAIT_NS),
        ms(&f, S_HELPER_NS),
        n(&f, S_ASKS),
        ms(&f, S_ASK_NS),
        ms(&f, S_COPY_NS),
        f[S_LONGEST_NS] / 1e6,
        n(&f, S_SPREADS),
        ms(&f, S_SPREAD_NS),
        n(&f, S_CUT),
        n(&f, S_CUT_PIECES),
        n(&f, S_HELPED),
        ms(&f, S_HELPED_NS),
        n(&s, S_CALLS),
        n(&s, S_SPANS),
        mb(&s, S_SPAN_BYTES),
        ms(&s, S_PLAN_NS),
        n(&s, S_ASKS),
        ms(&s, S_ASK_NS),
        n(&s, S_PAGES),
        n(&s, S_PAGES_SKIPPED),
        n(&s, S_PAGES_MERGED),
        mb(&s, S_READ),
        mb(&s, S_CHANGED),
        ms(&s, S_COPY_NS),
        ms(&s, S_OWN_NS),
        ms(&s, S_HELPER_NS),
        s[S_LONGEST_NS] / 1e6,
        n(&s, S_SPREADS),
        ms(&s, S_SPREAD_NS),
        n(&s, S_SETTLES),
    );
}

/// Kinds of calls into the graphics driver of a counted thread, for the census of
/// [`driver`]: they are counted inside the parts (not a part of their own), so a line can
/// say how much of its thread's time is in the driver and in which calls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(crate) enum Call {
    /// Objects made: buffers, lists of ours and their allocators.
    Create,
    /// Commands recorded on lists of ours (copies, barriers, dispatches), as spans.
    Record,
    /// `ID3D12CommandAllocator::Reset` with `ID3D12GraphicsCommandList::Reset`.
    Reset,
    /// `ID3D12GraphicsCommandList::Close`.
    Close,
    /// `ExecuteCommandLists`.
    Execute,
    /// `ID3D12CommandQueue::Signal`.
    Signal,
    /// `SetEventOnCompletion` (the wait itself is not counted).
    Event,
}

/// The number of kinds of [`Call`].
const CALLS: usize = Call::Event as usize + 1;

/// Since the line, per line and kind of [`Call`]: the calls and their nanoseconds.
static DRIVER: [[[AtomicU64; 2]; CALLS]; LINES] = [const { [const { [const { AtomicU64::new(0) }; 2] }; CALLS] }; LINES];

/// Since the line: objects made ([`Call::Create`]) on the submitting thread per part they
/// were made in, and their nanoseconds.
static MADE_IN: [[AtomicU64; 2]; PARTS] = [const { [const { AtomicU64::new(0) }; 2] }; PARTS];

/// A call into the driver timed until the guard is dropped; on a thread not counted
/// nothing is counted and the clock is not read.
pub(crate) struct Driver {
    line: u8,
    kind: u8,
    began: u64,
}

/// A call of `kind` until the guard is dropped.
#[inline]
pub(crate) fn driver(kind: Call) -> Driver {
    let Some(slot) = slot() else {
        return Driver { line: u8::MAX, kind: 0, began: 0 };
    };
    // Inside another call's span: counted, its time is the outer one's.
    let outer = IN_DRIVER.replace(true);
    Driver { line: slot.line, kind: kind as u8, began: if outer { u64::MAX } else { now_ns() } }
}

/// `f`, counted as a call of `kind`.
#[inline]
pub(crate) fn call<R>(kind: Call, f: impl FnOnce() -> R) -> R {
    let _call = driver(kind);
    f()
}

impl Drop for Driver {
    #[inline]
    fn drop(&mut self) {
        if self.line == u8::MAX {
            return;
        }
        let spent = if self.began == u64::MAX {
            0
        } else {
            IN_DRIVER.set(false);
            now_ns().saturating_sub(self.began)
        };
        let (line, kind) = (usize::from(self.line), usize::from(self.kind));
        DRIVER[line][kind][0].fetch_add(1, Relaxed);
        DRIVER[line][kind][1].fetch_add(spent, Relaxed);
        if kind == Call::Create as usize
            && line == Line::Submit as usize
            && let Some(slot) = slot()
        {
            let part = usize::from(slot.part.load(Relaxed));
            MADE_IN[part][0].fetch_add(1, Relaxed);
            MADE_IN[part][1].fetch_add(spent, Relaxed);
        }
    }
}

/// The census of `line`, per frame: the calls of each kind and their ms; and the sum.
fn driver_text(line: usize, frames: f64) -> (String, f64) {
    let taken: Vec<[f64; 2]> =
        DRIVER[line].iter().map(|d| [d[0].swap(0, Relaxed) as f64 / frames, d[1].swap(0, Relaxed) as f64 / 1e6 / frames]).collect();
    let all: f64 = taken.iter().map(|t| t[1]).sum();
    let names = ["objects made", "recording on lists of ours", "list resets", "closes", "ExecuteCommandLists", "signals", "SetEventOnCompletion"];
    let text = names
        .iter()
        .zip(&taken)
        .filter(|(_, t)| t[0] > 0.0)
        .map(|(name, t)| format!("{name} {:.1}x {:.2} ms", t[0], t[1]))
        .collect::<Vec<_>>()
        .join(", ");
    (if text.is_empty() { "none".to_owned() } else { text }, all)
}

/// The kernel askings of `line`, per frame.
fn kernel_text(line: usize, frames: f64) -> String {
    let [n, ns, pages] = [0, 1, 2].map(|i| KERNEL[line][i].swap(0, Relaxed) as f64 / frames);
    format!("{n:.1} kernel askings of the write watch {:.2} ms finding {pages:.0} pages written", ns / 1e6)
}

/// Charges every counted thread up to now and takes the parts: ms per frame by line and
/// part, the threads of each line, and the ms per frame of the clock since the last line.
fn take(frames: f64) -> (Vec<Vec<f64>>, [usize; LINES], f64) {
    let now = now_ns();
    let mut threads = [0usize; LINES];
    for slot in SLOTS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        charge(slot, now);
        threads[usize::from(slot.line)] += 1;
    }
    let since = TAKEN.swap(now, Relaxed);
    let clock = if since == 0 { 0.0 } else { now.saturating_sub(since) as f64 / 1e6 / frames };
    let spent = SPENT.iter().map(|line| line.iter().map(|s| s.swap(0, Relaxed) as f64 / 1e6 / frames).collect()).collect();
    (spent, threads, clock)
}

/// The lines, with the frame line: ms per frame of each part over `frames` frames. The
/// busy ms per frame of the submitting thread and of the thread that lands flights.
pub(crate) fn line(frames: f64) -> [f64; 2] {
    if frames <= 0.0 {
        return [0.0; 2];
    }
    let (spent, threads, clock) = take(frames);
    let busy = |line: Line, idle: &[Part]| {
        let p = &spent[line as usize];
        p.iter().sum::<f64>() - idle.iter().map(|&i| p[i as usize]).sum::<f64>()
    };
    let busy = [
        busy(Line::Submit, &[Part::Idle, Part::Translating, Part::Waits]),
        busy(Line::Relay, &[Part::Idle, Part::RelayCard]),
    ];
    submit_line(&spent[Line::Submit as usize], threads[0], clock, frames);
    for line in 1..LINES {
        if threads[line] == 0 {
            continue;
        }
        let p = &spent[line];
        let counted: f64 = p.iter().sum();
        let idle = p[Part::Idle as usize] + p[Part::RelayCard as usize];
        let parts: Vec<String> = LINE_PARTS[line]
            .iter()
            .filter(|&&part| p[part as usize] >= 0.05 || part == Part::Idle)
            .map(|&part| format!("{} {:.1}", PART_TEXT[part as usize], p[part as usize]))
            .collect();
        // (A part this line does not name, if a call of another's runs on it.)
        let others: Vec<String> = (0..PARTS)
            .filter(|&i| p[i] >= 0.05 && !LINE_PARTS[line].iter().any(|&q| q as usize == i))
            .map(|i| format!("{} {:.1}", PART_TEXT[i], p[i]))
            .collect();
        let (calls, in_driver) = driver_text(line, frames);
        tracing::info!(
            "{}, ms PER FRAME over the last second, each moment in one part only ({counted:.1} ms counted of {:.1} ms of the \
             clock of its {} thread(s); busy {:.1}): {}{}{} || inside the parts: driver calls {in_driver:.2} ms ({calls}); {}",
            LINE_TEXT[line],
            clock * threads[line] as f64,
            threads[line],
            counted - idle,
            parts.join(", "),
            if others.is_empty() { "" } else { "; also " },
            others.join(", "),
            kernel_text(line, frames),
        );
    }
    #[cfg(windows)]
    crate::list::given_back_line(frames);
    busy
}

/// The submitting thread's lines.
fn submit_line(p: &[f64], threads: usize, clock: f64, frames: f64) {
    let counted: f64 = p.iter().sum();
    let [waits, longest] = [0, 1].map(|i| TRANSLATION_WAITS[i].swap(0, Relaxed));
    let [others, others_ns] = [0, 1].map(|i| OTHERS[i].swap(0, Relaxed));
    let a: Vec<f64> = AROUND.iter().map(|a| a.swap(0, Relaxed) as f64).collect();
    if threads == 0 && others == 0 {
        return;
    }
    let ms = |part: Part| p[part as usize];
    let busy = counted - ms(Part::Idle) - ms(Part::Translating) - ms(Part::Waits);
    tracing::info!(
        "the thread that prepares and sends submissions (victory-submit), ms PER FRAME of that one thread over the last \
         second, each moment in one part only ({counted:.1} ms counted of {clock:.1} ms of its clock; busy {busy:.1}): idle \
         with nothing in the line {:.1}; the line standing at lists being translated {:.1} ({:.1} such waits a frame, the \
         longest {:.1} ms); standing at a fence or memory value {:.1} || the line's bookkeeping {:.1}, taking the host lists \
         out of translated lists {:.1} | presents {:.1} || in submissions: the submission lock {:.1}, steps given to the card \
         planned (VICTORY_CARD_STEPS) {:.1}, waiting for their slots made beside (VICTORY_CARD_STEPS_BESIDE) {:.1}, the \
         look whether flights must land {:.1}, waiting for the landing thread {:.1}, \
         waiting for the card {:.1}, copying back here {:.1}, asking for the heaps' records {:.1}, the sweep {:.1}, gathering \
         what to ask the write watch {:.1}, the one asking of the write watch {:.1}, the look for title bytes under flights' \
         writes {:.1}, refreshes ahead of shader writes {:.1} | the lists' steps: title buffer copies {:.1}, fills of upload \
         memory {:.1}, copies at their place {:.1}, refreshes of host copies {:.1}, our own steps {:.1}, snapshots of \
         shader-written ranges {:.1}, textures {:.1}, going over the steps {:.1}, the lists' preludes {:.1} | what shaders \
         may write declared {:.1}; card copies sent up: changed ranges taken {:.1}, bytes taken out of the CPU sides \
         (VICTORY_SEND_OWN) {:.1}, the send recorded and sent {:.1}, the rest of it (plans, the compare's list) {:.1}; \
         waiting for the snapshots taken beside {:.1}, waiting for the heaps' records {:.1}, slots waiting for textures made \
         {:.1}, ExecuteCommandLists and its signal {:.1}, landed host lists reset {:.1}, the rest of the submissions {:.1} || \
         waiting for helper threads to finish jobs shared with them: shadow::wide {:.1}, land::each and each_under {:.1}; \
         submissions prepared by other threads {:.1} a frame, {:.1} ms a frame (not counted above)",
        ms(Part::Idle),
        ms(Part::Translating),
        waits as f64 / frames,
        longest as f64 / 1000.0,
        ms(Part::Waits),
        ms(Part::Lines),
        ms(Part::Detach),
        ms(Part::Present),
        ms(Part::SubmitLock),
        ms(Part::CardSteps),
        ms(Part::CardSlotsWait),
        ms(Part::Blocked),
        ms(Part::LandWait),
        ms(Part::CardWait),
        ms(Part::CopyBack),
        ms(Part::HeapBegin),
        ms(Part::Sweep),
        ms(Part::AskGather),
        ms(Part::AskOnce),
        ms(Part::Stale),
        ms(Part::RefreshAhead),
        ms(Part::CopySteps),
        ms(Part::Fills),
        ms(Part::Placed),
        ms(Part::Refresh),
        ms(Part::OurSteps),
        ms(Part::Snapshots),
        ms(Part::Textures),
        ms(Part::Steps),
        ms(Part::Preludes),
        ms(Part::Declare),
        ms(Part::CardTake),
        ms(Part::CardSendTake),
        ms(Part::CardRecord),
        ms(Part::CardCopies),
        ms(Part::SnapshotsWait),
        ms(Part::HeapWait),
        ms(Part::MakeWaiting),
        ms(Part::Execute),
        ms(Part::LandLists),
        ms(Part::Submission),
        ms(Part::WideWait),
        ms(Part::PoolWait),
        others as f64 / frames,
        others_ns as f64 / 1e6 / frames,
    );
    let submissions = a[A_SUBMISSIONS].max(1.0);
    let f = |i: usize| a[i] / frames;
    tracing::info!(
        "around the submissions of the thread that prepares and sends them, per frame: {:.1} submissions prepared, {:.1} \
         lists ({:.1} parts of submissions joined into others, VICTORY_JOIN_PARTS; {:.2} cut behind a copy at its place); \
         {:.1} presents; {:.1} of them had steps done on the card (VICTORY_CARD_STEPS); {:.1} waits for the landing thread; \
         the one asking of the write watch, per submission: {:.1} ranges touching {:.1} blocks of 1 MiB; the walk over the \
         steps: {:.0} lists, {:.0} preludes recorded, steps by kind: {:.0} copies, {:.0} fills, {:.0} copies at their place, \
         {:.0} refreshes, {:.0} of ours, {:.0} ranges shaders write, {:.0} textures, {:.0} planes; {:.1} flushes of \
         refreshes bringing {:.0} host copies up to date; {:.2} sweeps",
        f(A_SUBMISSIONS),
        f(A_LISTS),
        f(A_PARTS),
        f(A_CUTS),
        f(A_PRESENTS),
        f(A_CARD_STEPS),
        f(A_LAND_WAITS),
        a[A_ASK_RANGES] / submissions,
        a[A_ASK_BLOCKS] / submissions,
        f(A_WALKED_LISTS),
        f(A_PRELUDES),
        f(A_STEPS),
        f(A_STEPS + 1),
        f(A_STEPS + 2),
        f(A_STEPS + 3),
        f(A_STEPS + 4),
        f(A_STEPS + 5),
        f(A_STEPS + 6),
        f(A_STEPS + 7),
        f(A_FLUSHES),
        f(A_FLUSHED),
        f(A_SWEEPS),
    );
    card_line(frames);
    let sends = a[A_CARD_SENDS].max(1.0);
    let ms = |i: usize| a[i] / 1e6 / frames;
    tracing::info!(
        "card copies sent up, per frame: {:.1} submissions sent a list up ({:.1} of them in front of the submission's \
         lists, VICTORY_CARD_SEND_ONE_EXECUTE); {:.0} copies sent to ({:.1} a send), {:.0} ranges taken ({:.0} joined into \
         others across gaps, VICTORY_CARD_SEND_JOIN, {:.2} MB of gaps with them), {:.1} MB sent; {:.0} copies recorded, \
         {:.0} words as pairs in {:.0} dispatches; {:.0} hash passes over {:.0} pieces after the sends, {:.0} compare passes \
         | ms: bytes taken out of the CPU sides: planned {:.2}, pairs written {:.2}, runs copied {:.2} ({:.1} takes copied on \
         shadow::wide's threads, VICTORY_SEND_WIDE_KB); the send recorded {:.2}, its own ExecuteCommandLists {:.2}; the \
         compare's list recorded {:.2} || the lists' preludes, ms: barriers worked out {:.2}, recorded {:.2} ({:.1} preludes \
         recorded on victory-under's threads, VICTORY_PRELUDE_WIDE)",
        f(A_CARD_SENDS),
        f(A_CARD_DEFERRED),
        f(A_CARD_COPIES),
        a[A_CARD_COPIES] / sends,
        f(A_CARD_RANGES),
        f(A_CARD_JOINED),
        f(A_CARD_GAP_BYTES) / 1e6,
        f(A_CARD_BYTES) / 1e6,
        f(A_CARD_RUNS),
        f(A_CARD_WORDS),
        f(A_CARD_DISPATCHES),
        f(A_CARD_HASH_PASSES),
        f(A_CARD_HASH_PIECES),
        f(A_CARD_COMPARES),
        ms(A_CARD_NS_PLAN),
        ms(A_CARD_NS_PAIRS),
        ms(A_CARD_NS_COPY),
        f(A_CARD_WIDE),
        ms(A_CARD_NS_RECORD),
        ms(A_CARD_NS_EXECUTE),
        ms(A_CARD_NS_COMPARE),
        ms(A_PRELUDE_NS_PLAN),
        ms(A_PRELUDE_NS_RECORD),
        f(A_PRELUDE_WIDE),
    );
    let (calls, in_driver) = driver_text(Line::Submit as usize, frames);
    let mut made: Vec<(usize, f64, f64)> = MADE_IN
        .iter()
        .enumerate()
        .map(|(i, m)| (i, m[0].swap(0, Relaxed) as f64 / frames, m[1].swap(0, Relaxed) as f64 / 1e6 / frames))
        .filter(|m| m.1 > 0.0)
        .collect();
    made.sort_by(|a, b| b.2.total_cmp(&a.2));
    let by_part: Vec<String> = made.iter().take(5).map(|&(i, n, ms)| format!("{} {n:.1}x {ms:.2} ms", PART_NAMES[i])).collect();
    tracing::info!(
        "driver and kernel calls of the thread that prepares and sends submissions (victory-submit), PER FRAME, counted \
         inside the parts of its line: driver calls {in_driver:.2} ms ({calls}; objects made by part: {}); {}",
        if by_part.is_empty() { "none".to_owned() } else { by_part.join(", ") },
        kernel_text(Line::Submit as usize, frames),
    );
    sub_line(frames);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spin(micros: u64) {
        let began = std::time::Instant::now();
        while began.elapsed().as_micros() < u128::from(micros) {
            std::hint::spin_loop();
        }
    }

    /// Each moment goes to one part: the parts add up to the thread's clock, an inner part
    /// is not counted in the outer one, and a carved span moves from one to the other.
    #[test]
    fn parts_add_up() {
        std::thread::spawn(|| {
            // (A line no other test uses.)
            let line = Line::HeapSync as usize;
            let before: Vec<u64> = SPENT[line].iter().map(|s| s.load(Relaxed)).collect();
            this_thread(Line::HeapSync);
            let began = std::time::Instant::now();
            {
                let _steps = enter(Part::Steps);
                spin(2000);
                {
                    let _fills = enter(Part::Fills);
                    spin(3000);
                }
                let carved = std::time::Instant::now();
                spin(1000);
                carve(Part::CopySteps, carved.elapsed());
            }
            let lines = enter(Part::Lines);
            drop(lines);
            let clock = began.elapsed().as_nanos() as u64;
            let spent: Vec<u64> = SPENT[line].iter().zip(&before).map(|(s, b)| s.load(Relaxed) - b).collect();
            let sum: u64 = spent.iter().sum();
            assert!(sum <= clock + 200_000 && sum + 500_000 > clock, "{sum} of {clock}");
            assert!(spent[Part::Fills as usize] >= 3_000_000);
            assert!(spent[Part::CopySteps as usize] >= 1_000_000);
            assert!(spent[Part::Steps as usize] >= 2_000_000 && spent[Part::Steps as usize] < 2_900_000);
        })
        .join()
        .unwrap();
    }

    /// The printer charges a thread's current part up to its moment: a thread that stands
    /// in one part is counted as it stands, and nothing twice.
    #[test]
    fn a_thread_standing_is_counted_by_the_printer() {
        let line = Line::Ahead as usize;
        let (ready, go) = (std::sync::Arc::new(std::sync::Barrier::new(2)), std::sync::Arc::new(std::sync::Barrier::new(2)));
        let (r, g) = (ready.clone(), go.clone());
        let standing = std::thread::spawn(move || {
            this_thread(Line::Ahead);
            let _card = enter(Part::AheadCard);
            r.wait();
            spin(3000);
            g.wait();
        });
        ready.wait();
        let before = SPENT[line][Part::AheadCard as usize].load(Relaxed);
        spin(2000);
        let now = now_ns();
        for slot in SLOTS.lock().unwrap().iter().filter(|s| usize::from(s.line) == line) {
            charge(slot, now);
        }
        let charged = SPENT[line][Part::AheadCard as usize].load(Relaxed) - before;
        go.wait();
        standing.join().unwrap();
        assert!(charged >= 1_500_000, "{charged}");
    }

    /// The names the census prints are the parts' own, and every part has a text.
    #[test]
    fn part_names_match() {
        for part in [Part::Lines, Part::Refresh, Part::CardCopies, Part::LandTell, Part::HeapRound, Part::Job] {
            assert_eq!(PART_NAMES[part as usize], format!("{part:?}"));
        }
        assert_eq!(PART_TEXT.len(), PARTS);
    }

    /// A driver call is counted by kind on its thread's line, and the parts' sum is not
    /// changed by it.
    #[test]
    fn driver_calls_counted() {
        std::thread::spawn(|| {
            this_thread(Line::WidePool);
            let line = Line::WidePool as usize;
            let before = DRIVER[line][Call::Execute as usize][0].load(Relaxed);
            {
                let _t = enter(Part::Job);
                call(Call::Execute, || spin(100));
                // Nested: counted, its time is the outer one's.
                let _outer = driver(Call::Record);
                call(Call::Execute, || spin(10));
            }
            assert_eq!(DRIVER[line][Call::Execute as usize][0].load(Relaxed) - before, 2);
        })
        .join()
        .unwrap();
    }

    /// A site's counts go to the site this thread works for, a job's time to the helpers'
    /// count off the submitting thread, and the longest job is kept.
    #[test]
    fn site_counts_go_where_the_thread_works() {
        std::thread::spawn(|| {
            let helper = SUB[Site::Stale as usize][S_HELPER_NS].load(Relaxed);
            let asks = SUB[Site::Stale as usize][S_ASKS].load(Relaxed);
            sub_here(S_ASKS, 1);
            assert_eq!(SUB[Site::Stale as usize][S_ASKS].load(Relaxed), asks);
            {
                let _site = at_site(Site::Stale);
                assert_eq!(site(), Site::Stale);
                sub_here(S_ASKS, 2);
                let _inner = at_site(Site::Front);
                assert_eq!(site(), Site::Front);
            }
            assert_eq!(site(), Site::None);
            assert!(SUB[Site::Stale as usize][S_ASKS].load(Relaxed) >= asks + 2);
            drop(Timed(Site::Stale, std::time::Instant::now() - std::time::Duration::from_millis(3)));
            assert!(SUB[Site::Stale as usize][S_HELPER_NS].load(Relaxed) >= helper + 3_000_000);
            assert!(SUB[Site::Stale as usize][S_LONGEST_NS].load(Relaxed) >= 3_000_000);
        })
        .join()
        .unwrap();
    }

    /// On a thread not counted nothing is counted.
    #[test]
    fn other_threads_count_nothing() {
        std::thread::spawn(|| {
            let d = driver(Call::Execute);
            assert_eq!(d.line, u8::MAX);
            drop(d);
            let guard = enter(Part::Execute);
            assert_eq!(guard.0, u8::MAX);
            assert!(!here() && !counted());
        })
        .join()
        .unwrap();
    }
}
