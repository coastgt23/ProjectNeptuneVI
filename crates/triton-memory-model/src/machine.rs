//! The publication machine of `docs/unified-memory.md` ("The machine") over split
//! memory: the guest's memory is the CPU side, and each backing store has a GPU copy that
//! commands run on. Bytes move between the two only by publication: CPU to GPU at submission
//! and at a signal that releases work, GPU to CPU at observed completion, at a load fault, or
//! (with [`Delivery::Eager`]) as soon as a command completes.
//!
//! A GPU command is not one step here: each of its operations is, so deliveries and CPU steps
//! interleave with a command that is storing. Uploads and deliveries are single steps; rule 5
//! makes that exact, since no copy runs while a writer of its range is running.
//!
//! Protection is implied, not modelled as page flags: a CPU access through a unit with an
//! undelivered writer faults. A store is detected per view and unit (`dirty`), as write
//! watching and guard pages detect it per virtual page.

use std::collections::BTreeSet;
use std::fmt;

use crate::explore::{Model, Next};
use crate::program::{Addr, Cpu, Item, ItemRef, Loads, Op, Program, REGS};

/// How a CPU store meets an undelivered GPU store to its protection unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stores {
    /// Exclusive ownership: a store fault waits for writers that are running or runnable and
    /// takes their bytes, and proceeds at once past gated ones (rule 4). Transfers move whole
    /// units, which rule 6 allows only because one side holds a unit's undelivered stores.
    Ownership,
    /// Twins and differences: stores never wait. Each copy keeps a twin, the bytes as of the
    /// last publication; a transfer moves only the bytes its source changed against the twin
    /// and advances the twin (rules 2 and 3).
    Merge,
}

/// When GPU stores reach the CPU besides observed completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// When a CPU load faults on the unit.
    OnDemand,
    /// As soon as no writer of the range is running, whether or not anything reads it; loads
    /// never fault. The running implementation's relay works this way.
    Eager,
}

/// One injected bug, named by what it gets wrong. Each witness's "Catches" column in
/// `docs/unified-memory-tests.md` names the bug its mutant injects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutant {
    /// W3: CPU stores reach the GPU at submission but not at a signal that releases work.
    UploadOnlyAtSubmission,
    /// W3, with [`Stores::Merge`]: the twin keeps the original bytes and never advances.
    StaleAncestor,
    /// W2, with [`Stores::Ownership`]: a store fault waits for gated writers too.
    FaultWaitsOnGated,
    /// W1, with [`Stores::Merge`]: a delivery copies whole units, not the bytes the GPU changed.
    WholeUnitDelivery,
    /// W4: GPU stores reach the CPU only when the guest observes a fence.
    DeliveryOnlyAtObservation,
    /// W4, with [`Delivery::OnDemand`]: a load fault copies the range word by word while a
    /// writer may still store to it, then counts that writer delivered.
    CopyWhileStoring,
    /// W6: a copy per guest view instead of per backing store.
    TrackByAddress,
    /// W7: host writes for the guest land without being reported as CPU stores.
    UnreportedHostWrite,
    /// W8: a view stays bound to the copy it was first bound to across a remap.
    StaleGeneration,
    /// W9: observing one queue's fence counts every submitted writer of the range delivered.
    OneVersionForAllQueues,
    /// W11, with [`Stores::Merge`]: an upload into a range whose earlier writer has started and
    /// is not delivered leaves the twin as it was, as a snapshot taken once per range while
    /// writers are pending would.
    AncestorHeldWhileInFlight,
    /// W12, with [`Delivery::Eager`]: a delivery runs while a later writer of the range stores,
    /// and a writer that leaves the bytes as the writer before it left them counts delivered
    /// with no copy, as a fetch beside later flights and a compare against the previous
    /// flight's end would.
    FetchTornByLaterFlight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub stores: Stores,
    pub delivery: Delivery,
    pub mutant: Option<Mutant>,
}

impl Config {
    pub const fn new(stores: Stores, delivery: Delivery) -> Config {
        Config {
            stores,
            delivery,
            mutant: None,
        }
    }

    pub const fn with(self, mutant: Mutant) -> Config {
        Config {
            mutant: Some(mutant),
            ..self
        }
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}/{:?}", self.stores, self.delivery)?;
        if let Some(m) = self.mutant {
            write!(f, " with {m:?}")?;
        }
        Ok(())
    }
}

/// The machines that must pass every witness.
pub const CORRECT: [Config; 4] = [
    Config::new(Stores::Ownership, Delivery::OnDemand),
    Config::new(Stores::Ownership, Delivery::Eager),
    Config::new(Stores::Merge, Delivery::OnDemand),
    Config::new(Stores::Merge, Delivery::Eager),
];

pub(crate) struct Machine<'p> {
    pub program: &'p Program,
    pub config: Config,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct State {
    /// Per backing store: the guest's memory.
    cpu: Vec<Vec<u8>>,
    copies: Vec<Copy>,
    /// Per view and protection unit: a CPU store detected since the unit's last upload.
    dirty: Vec<Vec<bool>>,
    /// The backing store each view shows.
    views: Vec<usize>,
    /// With [`Mutant::StaleGeneration`]: the copy each view was first bound to.
    bound: Vec<Option<usize>>,
    threads: Vec<Thread>,
    queues: Vec<Queue>,
    fences: Vec<Fence>,
    ios: Vec<Io>,
    races: u8,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Copy {
    owner: Owner,
    gpu: Vec<u8>,
    /// With [`Stores::Merge`]: the bytes both sides agreed on at the last publication.
    twin: Vec<u8>,
    /// With [`Mutant::FetchTornByLaterFlight`]: the bytes as the last completed writer left
    /// them.
    ended: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Owner {
    Backing(usize),
    /// With [`Mutant::TrackByAddress`].
    View(usize),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Thread {
    pc: u16,
    loads: Vec<u8>,
    /// Per queue: how many of its items happen before this thread's next step.
    clock: Vec<u16>,
    /// With [`Mutant::CopyWhileStoring`]: the copy a load fault is moving word by word.
    transfer: Option<Transfer>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Transfer {
    copy: usize,
    word: usize,
    /// Writers the copy counts as delivered once it ends.
    marks: Vec<(usize, usize)>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Queue {
    slots: Vec<Slot>,
    head: usize,
    clock: Vec<u16>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Slot {
    item: ItemRef,
    run: Run,
    delivered: bool,
    /// A command's bindings, resolved to copies at submission; empty for fence items.
    bindings: Vec<(usize, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Run {
    Pending,
    Running { op: u8, regs: [u8; REGS] },
    Completed,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Fence {
    value: u64,
    /// Per queue: how many of its items happen before the latest signal.
    clock: Vec<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Io {
    Idle,
    Pending(Addr, u8),
    Landed,
}

/// A step's result: `None` when it cannot be taken now; `Err` names a broken invariant.
type Step = Result<Option<State>, &'static str>;

fn join(into: &mut [u16], from: &[u16]) {
    for (a, b) in into.iter_mut().zip(from) {
        *a = (*a).max(*b);
    }
}

impl Machine<'_> {
    fn is(&self, m: Mutant) -> bool {
        self.config.mutant == Some(m)
    }

    fn units(&self) -> usize {
        self.program.words() / self.program.unit
    }

    fn backing(&self, s: &State, c: usize) -> usize {
        match s.copies[c].owner {
            Owner::Backing(b) => b,
            Owner::View(v) => s.views[v],
        }
    }

    /// The copy CPU accesses through `view` are tracked against.
    fn cpu_copy(&self, s: &State, view: usize) -> usize {
        let owner = if self.is(Mutant::TrackByAddress) {
            Owner::View(view)
        } else {
            Owner::Backing(s.views[view])
        };
        s.copies
            .iter()
            .position(|c| c.owner == owner)
            .expect("every backing store has its copy")
    }

    /// The copy a binding of `view` resolves to at submission.
    fn gpu_copy(&self, s: &mut State, view: usize) -> usize {
        if !self.is(Mutant::StaleGeneration) {
            return self.cpu_copy(s, view);
        }
        if let Some(c) = s.bound[view] {
            return c;
        }
        let c = self.cpu_copy(s, view);
        s.bound[view] = Some(c);
        c
    }

    /// The views whose detected stores a copy's tracker reads.
    fn sees(&self, s: &State, c: usize) -> Vec<usize> {
        match s.copies[c].owner {
            Owner::View(v) => vec![v],
            Owner::Backing(b) => (0..s.views.len()).filter(|&v| s.views[v] == b).collect(),
        }
    }

    /// Commands that may store to copy `c`, as (queue, slot).
    fn writers(&self, s: &State, c: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (q, queue) in s.queues.iter().enumerate() {
            for (i, slot) in queue.slots.iter().enumerate() {
                if slot.bindings.iter().any(|&(b, w)| b == c && w) {
                    out.push((q, i));
                }
            }
        }
        out
    }

    fn slot<'s>(&self, s: &'s State, (q, i): (usize, usize)) -> &'s Slot {
        &s.queues[q].slots[i]
    }

    /// Per queue and slot: whether the item will execute with no further CPU step. A pending
    /// command that will not is gated.
    fn runnable(&self, s: &State) -> Vec<Vec<bool>> {
        let mut fences: Vec<u64> = s.fences.iter().map(|f| f.value).collect();
        let mut heads: Vec<usize> = s.queues.iter().map(|q| q.head).collect();
        let mut out: Vec<Vec<bool>> = s
            .queues
            .iter()
            .map(|q| vec![false; q.slots.len()])
            .collect();
        loop {
            let mut moved = false;
            for (q, queue) in s.queues.iter().enumerate() {
                while let Some(slot) = queue.slots.get(heads[q]) {
                    match self.program.item(slot.item) {
                        Item::Wait { fence, value } if fences[*fence] < *value => break,
                        Item::Signal { fence, value } => {
                            fences[*fence] = fences[*fence].max(*value)
                        }
                        _ => {}
                    }
                    out[q][heads[q]] = true;
                    heads[q] += 1;
                    moved = true;
                }
            }
            if !moved {
                return out;
            }
        }
    }

    fn deliverable(&self, s: &State, c: usize) -> bool {
        let writers = self.writers(s, c);
        let slots = || writers.iter().map(|&w| self.slot(s, w));
        slots().any(|w| !w.delivered && w.run == Run::Completed)
            && (self.is(Mutant::FetchTornByLaterFlight)
                || !slots().any(|w| matches!(w.run, Run::Running { .. })))
    }

    /// Moves one word of copy `c` to the CPU side.
    fn word_to_cpu(&self, s: &mut State, c: usize, w: usize) {
        let b = self.backing(s, c);
        let gpu = s.copies[c].gpu[w];
        if self.config.stores == Stores::Ownership || self.is(Mutant::WholeUnitDelivery) {
            s.cpu[b][w] = gpu;
            return;
        }
        let twin = s.copies[c].twin[w];
        if gpu == twin {
            return;
        }
        let cpu = s.cpu[b][w];
        if cpu != twin && cpu != gpu {
            // Rule 3: both sides changed the byte with no edge between them. The publishing
            // side wins.
            s.races = s.races.saturating_add(1);
        }
        s.cpu[b][w] = gpu;
        if !self.is(Mutant::StaleAncestor) {
            s.copies[c].twin[w] = gpu;
        }
    }

    /// Delivers every completed writer of copy `c`. The caller has checked that none is
    /// running (rule 5).
    fn deliver(&self, s: &mut State, c: usize) -> Result<(), &'static str> {
        if self.config.stores == Stores::Ownership {
            let seen = self.sees(s, c);
            if (0..self.units()).any(|u| seen.iter().any(|&v| s.dirty[v][u])) {
                return Err(
                    "rule 6: a whole-unit delivery would overwrite CPU stores not yet published",
                );
            }
        }
        for w in 0..self.program.words() {
            self.word_to_cpu(s, c, w);
        }
        for w in self.writers(s, c) {
            let slot = &mut s.queues[w.0].slots[w.1];
            if slot.run == Run::Completed {
                slot.delivered = true;
            }
        }
        Ok(())
    }

    /// Moves the CPU stores detected in copy `c`'s units to the GPU side.
    fn upload(&self, s: &mut State, c: usize) -> Result<(), &'static str> {
        let b = self.backing(s, c);
        let seen = self.sees(s, c);
        let unit = self.program.unit;
        let started = self
            .writers(s, c)
            .into_iter()
            .map(|w| self.slot(s, w))
            .any(|w| !w.delivered && w.run != Run::Pending);
        let advance = !self.is(Mutant::StaleAncestor)
            && !(started && self.is(Mutant::AncestorHeldWhileInFlight));
        for u in 0..self.units() {
            if !seen.iter().any(|&v| s.dirty[v][u]) {
                continue;
            }
            if self.config.stores == Stores::Ownership {
                if started {
                    return Err(
                        "rule 6: a whole-unit upload would overwrite GPU stores not yet delivered",
                    );
                }
                s.copies[c].gpu[u * unit..(u + 1) * unit]
                    .copy_from_slice(&s.cpu[b][u * unit..(u + 1) * unit]);
            } else {
                for w in u * unit..(u + 1) * unit {
                    let (cpu, gpu, twin) = (s.cpu[b][w], s.copies[c].gpu[w], s.copies[c].twin[w]);
                    if cpu == twin {
                        continue;
                    }
                    if gpu != twin && gpu != cpu {
                        s.races = s.races.saturating_add(1);
                    }
                    s.copies[c].gpu[w] = cpu;
                    if advance {
                        s.copies[c].twin[w] = cpu;
                    }
                }
            }
            for &v in &seen {
                s.dirty[v][u] = false;
            }
        }
        Ok(())
    }

    /// Rule 1, CPU to GPU: uploads what every command this step released may load or store.
    fn publish(
        &self,
        s: &mut State,
        before: &[Vec<bool>],
        at_signal: bool,
    ) -> Result<(), &'static str> {
        if at_signal && self.is(Mutant::UploadOnlyAtSubmission) {
            return Ok(());
        }
        let after = self.runnable(s);
        let mut copies = BTreeSet::new();
        for (q, queue) in s.queues.iter().enumerate() {
            for (i, slot) in queue.slots.iter().enumerate() {
                let was = before
                    .get(q)
                    .and_then(|r| r.get(i))
                    .copied()
                    .unwrap_or(false);
                if after[q][i] && !was {
                    copies.extend(slot.bindings.iter().map(|&(c, _)| c));
                }
            }
        }
        copies.into_iter().try_for_each(|c| self.upload(s, c))
    }

    /// A CPU store, or a host write reported as one (rule 7). `Ok(false)`: it must wait.
    fn store(&self, s: &mut State, to: Addr, value: u8) -> Result<bool, &'static str> {
        let c = self.cpu_copy(s, to.view);
        if self.config.stores == Stores::Ownership {
            let runnable = self.runnable(s);
            let mut completed = false;
            for (q, i) in self.writers(s, c) {
                let w = self.slot(s, (q, i));
                if w.delivered {
                    continue;
                }
                match w.run {
                    Run::Running { .. } => return Ok(false),
                    Run::Pending if runnable[q][i] || self.is(Mutant::FaultWaitsOnGated) => {
                        return Ok(false);
                    }
                    Run::Pending => {}
                    Run::Completed => completed = true,
                }
            }
            if completed {
                self.deliver(s, c)?;
            }
        }
        let b = s.views[to.view];
        s.cpu[b][to.word] = value;
        s.dirty[to.view][to.word / self.program.unit] = true;
        Ok(true)
    }

    fn host_store(&self, s: &mut State, to: Addr, value: u8) -> Result<bool, &'static str> {
        if self.is(Mutant::UnreportedHostWrite) {
            let b = s.views[to.view];
            s.cpu[b][to.word] = value;
            return Ok(true);
        }
        self.store(s, to, value)
    }

    /// Rule 4 for a load: deliver host-completed writers unless one is still running, and
    /// otherwise read the current bytes. `Ok(true)`: a word-by-word transfer started instead.
    fn on_load(&self, s: &mut State, t: usize, view: usize) -> Result<bool, &'static str> {
        if self.config.delivery == Delivery::Eager || self.is(Mutant::DeliveryOnlyAtObservation) {
            return Ok(false);
        }
        let c = self.cpu_copy(s, view);
        if self.is(Mutant::CopyWhileStoring) {
            let runnable = self.runnable(s);
            let marks: Vec<_> = self
                .writers(s, c)
                .into_iter()
                .filter(|&(q, i)| {
                    let w = self.slot(s, (q, i));
                    !w.delivered && (w.run != Run::Pending || runnable[q][i])
                })
                .collect();
            if marks.is_empty() {
                return Ok(false);
            }
            s.threads[t].transfer = Some(Transfer {
                copy: c,
                word: 0,
                marks,
            });
            return Ok(true);
        }
        if self.deliverable(s, c) {
            self.deliver(s, c)?;
        }
        Ok(false)
    }

    /// Rule 1, GPU to CPU: the guest observes a fence, so every command its signal covers is
    /// delivered first. `Ok(false)`: not signalled yet, or a writer of a covered range still
    /// runs.
    fn observe(
        &self,
        s: &mut State,
        t: usize,
        fence: usize,
        value: u64,
    ) -> Result<bool, &'static str> {
        if s.fences[fence].value < value {
            return Ok(false);
        }
        let clock = s.fences[fence].clock.clone();
        let mut touched = BTreeSet::new();
        for (q, queue) in s.queues.iter().enumerate() {
            for slot in &queue.slots[..clock[q] as usize] {
                touched.extend(slot.bindings.iter().filter(|b| b.1).map(|b| b.0));
            }
        }
        let need: Vec<usize> = touched
            .iter()
            .copied()
            .filter(|&c| {
                self.writers(s, c)
                    .into_iter()
                    .map(|w| self.slot(s, w))
                    .any(|w| !w.delivered && w.run == Run::Completed)
            })
            .collect();
        let running = |c: usize| {
            self.writers(s, c)
                .into_iter()
                .any(|w| matches!(self.slot(s, w).run, Run::Running { .. }))
        };
        if need.iter().any(|&c| running(c)) {
            return Ok(false);
        }
        for &c in &need {
            self.deliver(s, c)?;
        }
        if self.is(Mutant::OneVersionForAllQueues) {
            for &c in &touched {
                for (q, i) in self.writers(s, c) {
                    s.queues[q].slots[i].delivered = true;
                }
            }
        }
        join(&mut s.threads[t].clock, &clock);
        Ok(true)
    }

    fn remap(&self, s: &mut State, view: usize) -> Result<(), &'static str> {
        let old = s.views[view];
        for c in 0..s.copies.len() {
            if self.backing(s, c) == old
                && self
                    .writers(s, c)
                    .into_iter()
                    .any(|w| !self.slot(s, w).delivered)
            {
                return Err("a mapping generation must outlive the work submitted against it");
            }
        }
        let words = self.program.words();
        let b = s.cpu.len();
        s.cpu.push(vec![0; words]);
        s.views[view] = b;
        if self.is(Mutant::TrackByAddress) {
            let c = self.cpu_copy(s, view);
            s.copies[c].gpu = vec![0; words];
            s.copies[c].twin = vec![0; words];
            s.copies[c].ended = vec![0; words];
        } else {
            s.copies.push(Copy {
                owner: Owner::Backing(b),
                gpu: vec![0; words],
                twin: vec![0; words],
                ended: vec![0; words],
            });
        }
        s.dirty[view].fill(false);
        Ok(())
    }

    fn cpu_step(&self, s: &State, t: usize) -> Step {
        let p = self.program;
        if s.threads[t].transfer.is_some() {
            return Ok(None);
        }
        let pc = s.threads[t].pc as usize;
        let Some(op) = p.threads[t].get(pc) else {
            return Ok(None);
        };
        let mut n = s.clone();
        match op {
            Cpu::Store(a, v) => {
                if !self.store(&mut n, *a, *v)? {
                    return Ok(None);
                }
            }
            Cpu::HostWrite(a, v) => {
                if !self.host_store(&mut n, *a, *v)? {
                    return Ok(None);
                }
            }
            Cpu::Load(a) => {
                if self.on_load(&mut n, t, a.view)? {
                    return Ok(Some(n));
                }
                let v = n.cpu[n.views[a.view]][a.word];
                n.threads[t].loads.push(v);
            }
            Cpu::Await(a, v) => {
                if self.on_load(&mut n, t, a.view)? {
                    return Ok(Some(n));
                }
                if n.cpu[n.views[a.view]][a.word] != *v {
                    // Not there yet: a step only if the fault delivered something.
                    return Ok((n != *s).then_some(n));
                }
                n.threads[t].loads.push(*v);
            }
            Cpu::Submit { queue, items } => {
                let before = self.runnable(&n);
                for (index, item) in items.iter().enumerate() {
                    let bindings = match item {
                        Item::Command(c) => c
                            .bindings
                            .iter()
                            .map(|b| (self.gpu_copy(&mut n, b.view), b.writable))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let item = ItemRef {
                        thread: t as u16,
                        pc: pc as u16,
                        index: index as u16,
                    };
                    n.queues[*queue].slots.push(Slot {
                        item,
                        run: Run::Pending,
                        delivered: false,
                        bindings,
                    });
                }
                self.publish(&mut n, &before, false)?;
            }
            Cpu::Signal { fence, value } => {
                let before = self.runnable(&n);
                let clock = n.threads[t].clock.clone();
                let f = &mut n.fences[*fence];
                f.value = f.value.max(*value);
                join(&mut f.clock, &clock);
                self.publish(&mut n, &before, true)?;
            }
            Cpu::Wait { fence, value } => {
                if !self.observe(&mut n, t, *fence, *value)? {
                    return Ok(None);
                }
            }
            Cpu::HostWriteAsync { io, to, value } => n.ios[*io] = Io::Pending(*to, *value),
            Cpu::IoWait(io) => {
                if n.ios[*io] != Io::Landed {
                    return Ok(None);
                }
            }
            Cpu::Remap(view) => self.remap(&mut n, *view)?,
        }
        n.threads[t].pc += 1;
        Ok(Some(n))
    }

    fn gpu_step(&self, s: &State, q: usize) -> Step {
        let queue = &s.queues[q];
        let head = queue.head;
        let Some(slot) = queue.slots.get(head) else {
            return Ok(None);
        };
        let mut n = s.clone();
        let advance = |n: &mut State| {
            n.queues[q].clock[q] = head as u16 + 1;
            n.queues[q].head += 1;
        };
        match self.program.item(slot.item) {
            Item::Wait { fence, value } => {
                if n.fences[*fence].value < *value {
                    return Ok(None);
                }
                let clock = n.fences[*fence].clock.clone();
                join(&mut n.queues[q].clock, &clock);
                advance(&mut n);
            }
            Item::Signal { fence, value } => {
                advance(&mut n);
                let clock = n.queues[q].clock.clone();
                let f = &mut n.fences[*fence];
                f.value = f.value.max(*value);
                join(&mut f.clock, &clock);
            }
            Item::Command(c) => {
                let (op, mut regs) = match slot.run {
                    Run::Pending => (0, [0; REGS]),
                    Run::Running { op, regs } => (op as usize, regs),
                    Run::Completed => unreachable!("a completed command has left the head"),
                };
                match c.ops.get(op) {
                    Some(&Op::Load { reg, binding, word }) => {
                        regs[reg] = n.copies[slot.bindings[binding].0].gpu[word]
                    }
                    Some(&Op::Store {
                        binding,
                        word,
                        value,
                    }) => {
                        let (copy, writable) = slot.bindings[binding];
                        if !writable {
                            return Err("a store through a read-only binding");
                        }
                        n.copies[copy].gpu[word] = value.eval(&regs);
                    }
                    None => {}
                }
                if op + 1 >= c.ops.len() {
                    n.queues[q].slots[head].run = Run::Completed;
                    if self.is(Mutant::FetchTornByLaterFlight) {
                        let written: Vec<usize> =
                            slot.bindings.iter().filter(|b| b.1).map(|b| b.0).collect();
                        let unchanged = written
                            .iter()
                            .all(|&c| n.copies[c].gpu == n.copies[c].ended);
                        for &c in &written {
                            n.copies[c].ended = n.copies[c].gpu.clone();
                        }
                        n.queues[q].slots[head].delivered = unchanged;
                    }
                    advance(&mut n);
                } else {
                    n.queues[q].slots[head].run = Run::Running {
                        op: op as u8 + 1,
                        regs,
                    };
                }
            }
        }
        Ok(Some(n))
    }

    fn transfer_step(&self, s: &State, t: usize) -> Option<State> {
        let transfer = s.threads[t].transfer.as_ref()?;
        let mut n = s.clone();
        self.word_to_cpu(&mut n, transfer.copy, transfer.word);
        if transfer.word + 1 < self.program.words() {
            n.threads[t].transfer.as_mut().expect("in flight").word += 1;
        } else {
            for &(q, i) in &transfer.marks {
                n.queues[q].slots[i].delivered = true;
            }
            n.threads[t].transfer = None;
        }
        Some(n)
    }
}

impl Model for Machine<'_> {
    type State = State;

    fn initial(&self) -> State {
        let p = self.program;
        let copy = |owner, bytes: &Vec<u8>| Copy {
            owner,
            gpu: bytes.clone(),
            twin: bytes.clone(),
            ended: bytes.clone(),
        };
        let copies = if self.is(Mutant::TrackByAddress) {
            p.views
                .iter()
                .enumerate()
                .map(|(v, &b)| copy(Owner::View(v), &p.backings[b]))
                .collect()
        } else {
            p.backings
                .iter()
                .enumerate()
                .map(|(b, bytes)| copy(Owner::Backing(b), bytes))
                .collect()
        };
        let queues = p.queues();
        State {
            cpu: p.backings.clone(),
            copies,
            dirty: vec![vec![false; self.units()]; p.views.len()],
            views: p.views.clone(),
            bound: vec![None; p.views.len()],
            threads: p
                .threads
                .iter()
                .map(|_| Thread {
                    pc: 0,
                    loads: Vec::new(),
                    clock: vec![0; queues],
                    transfer: None,
                })
                .collect(),
            queues: vec![
                Queue {
                    slots: Vec::new(),
                    head: 0,
                    clock: vec![0; queues]
                };
                queues
            ],
            fences: vec![
                Fence {
                    value: 0,
                    clock: vec![0; queues]
                };
                p.fences()
            ],
            ios: vec![Io::Idle; p.ios()],
            races: 0,
        }
    }

    fn finished(&self, s: &State) -> Option<Loads> {
        let done = s
            .threads
            .iter()
            .zip(&self.program.threads)
            .all(|(t, code)| t.pc as usize == code.len() && t.transfer.is_none());
        done.then(|| s.threads.iter().map(|t| t.loads.clone()).collect())
    }

    fn races(&self, s: &State) -> u8 {
        s.races
    }

    fn successors(&self, s: &State, out: &mut Vec<(String, Next<State>)>) {
        let mut push = |label: String, step: Step| match step {
            Ok(Some(n)) => out.push((label, Next::State(n))),
            Ok(None) => {}
            Err(why) => out.push((label, Next::Broken(why))),
        };
        for t in 0..s.threads.len() {
            let label = || match self.program.threads[t].get(s.threads[t].pc as usize) {
                Some(op) => format!("cpu{t}: {}", op.describe()),
                None => format!("cpu{t}: done"),
            };
            push(label(), self.cpu_step(s, t));
            if let Some(n) = self.transfer_step(s, t) {
                push(format!("cpu{t}: fault copies a word"), Ok(Some(n)));
            }
        }
        for q in 0..s.queues.len() {
            push(
                format!("q{q}: item {}", s.queues[q].head),
                self.gpu_step(s, q),
            );
        }
        for (i, io) in s.ios.iter().enumerate() {
            if let Io::Pending(to, value) = *io {
                let mut n = s.clone();
                let step = self.host_store(&mut n, to, value).map(|landed| {
                    n.ios[i] = Io::Landed;
                    landed.then_some(n)
                });
                push(format!("io{i}: lands"), step);
            }
        }
        if self.config.delivery == Delivery::Eager && !self.is(Mutant::DeliveryOnlyAtObservation) {
            for c in 0..s.copies.len() {
                if self.deliverable(s, c) {
                    let mut n = s.clone();
                    let step = self.deliver(&mut n, c).map(|()| Some(n));
                    push(format!("relay delivers copy {c}"), step);
                }
            }
        }
    }
}
