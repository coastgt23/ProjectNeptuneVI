//! The guest model: the console's one memory. Every interleaving that respects program order,
//! queue order, submission and fences, each load returning the latest store before it. A GPU
//! command is one step; the contract schedules a command's accesses separately only for
//! ranges the census marks as exchanged in mid-command, and no witness has one.

use crate::explore::{Model, Next};
use crate::program::{Cpu, Item, ItemRef, Loads, Op, Program, REGS};

pub(crate) struct Guest<'p> {
    pub program: &'p Program,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct State {
    memory: Vec<Vec<u8>>,
    /// The backing store each view shows.
    views: Vec<usize>,
    threads: Vec<Thread>,
    queues: Vec<Queue>,
    fences: Vec<u64>,
    ios: Vec<Io>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Thread {
    pc: u16,
    loads: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Queue {
    items: Vec<ItemRef>,
    head: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Io {
    Idle,
    Pending {
        backing: usize,
        word: usize,
        value: u8,
    },
    Landed,
}

impl Model for Guest<'_> {
    type State = State;

    fn initial(&self) -> State {
        let p = self.program;
        State {
            memory: p.backings.clone(),
            views: p.views.clone(),
            threads: p
                .threads
                .iter()
                .map(|_| Thread {
                    pc: 0,
                    loads: Vec::new(),
                })
                .collect(),
            queues: vec![Queue::default(); p.queues()],
            fences: vec![0; p.fences()],
            ios: vec![Io::Idle; p.ios()],
        }
    }

    fn finished(&self, s: &State) -> Option<Loads> {
        let done = s
            .threads
            .iter()
            .zip(&self.program.threads)
            .all(|(t, code)| t.pc as usize == code.len());
        done.then(|| s.threads.iter().map(|t| t.loads.clone()).collect())
    }

    fn successors(&self, s: &State, out: &mut Vec<(String, Next<State>)>) {
        let p = self.program;
        for (t, code) in p.threads.iter().enumerate() {
            let pc = s.threads[t].pc as usize;
            let Some(op) = code.get(pc) else { continue };
            let mut n = s.clone();
            n.threads[t].pc += 1;
            match op {
                Cpu::Store(a, v) | Cpu::HostWrite(a, v) => n.memory[s.views[a.view]][a.word] = *v,
                Cpu::Load(a) => {
                    let v = s.memory[s.views[a.view]][a.word];
                    n.threads[t].loads.push(v);
                }
                Cpu::Await(a, v) => {
                    if s.memory[s.views[a.view]][a.word] != *v {
                        continue;
                    }
                    n.threads[t].loads.push(*v);
                }
                Cpu::Submit { queue, items } => {
                    for index in 0..items.len() {
                        n.queues[*queue].items.push(ItemRef {
                            thread: t as u16,
                            pc: pc as u16,
                            index: index as u16,
                        });
                    }
                }
                Cpu::Signal { fence, value } => n.fences[*fence] = n.fences[*fence].max(*value),
                Cpu::Wait { fence, value } => {
                    if s.fences[*fence] < *value {
                        continue;
                    }
                }
                Cpu::HostWriteAsync { io, to, value } => {
                    n.ios[*io] = Io::Pending {
                        backing: s.views[to.view],
                        word: to.word,
                        value: *value,
                    };
                }
                Cpu::IoWait(io) => {
                    if s.ios[*io] != Io::Landed {
                        continue;
                    }
                }
                Cpu::Remap(view) => {
                    n.views[*view] = n.memory.len();
                    n.memory.push(vec![0; p.words()]);
                }
            }
            out.push((format!("cpu{t}: {}", op.describe()), Next::State(n)));
        }
        for (q, queue) in s.queues.iter().enumerate() {
            let Some(&r) = queue.items.get(queue.head) else {
                continue;
            };
            let mut n = s.clone();
            n.queues[q].head += 1;
            match p.item(r) {
                Item::Wait { fence, value } => {
                    if s.fences[*fence] < *value {
                        continue;
                    }
                }
                Item::Signal { fence, value } => n.fences[*fence] = n.fences[*fence].max(*value),
                Item::Command(c) => {
                    let backing = |binding: usize| s.views[c.bindings[binding].view];
                    let mut regs = [0u8; REGS];
                    for op in &c.ops {
                        match *op {
                            Op::Load { reg, binding, word } => {
                                regs[reg] = n.memory[backing(binding)][word]
                            }
                            Op::Store {
                                binding,
                                word,
                                value,
                            } => n.memory[backing(binding)][word] = value.eval(&regs),
                        }
                    }
                }
            }
            out.push((format!("q{q}: item {}", queue.head), Next::State(n)));
        }
        for (i, io) in s.ios.iter().enumerate() {
            if let Io::Pending {
                backing,
                word,
                value,
            } = *io
            {
                let mut n = s.clone();
                n.memory[backing][word] = value;
                n.ios[i] = Io::Landed;
                out.push((format!("io{i}: lands"), Next::State(n)));
            }
        }
    }
}
