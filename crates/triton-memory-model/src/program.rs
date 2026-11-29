//! Guest programs both models run: CPU threads, GPU queues, fences, and views of backing
//! stores. Memory is counted in words; a word is one byte of guest memory.

/// Registers a GPU command has.
pub const REGS: usize = 2;

/// A guest word: a view and a word offset in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub view: usize,
    pub word: usize,
}

pub const fn at(view: usize, word: usize) -> Addr {
    Addr { view, word }
}

#[derive(Clone, Debug)]
pub enum Cpu {
    Store(Addr, u8),
    /// A load whose value is part of the observed trace.
    Load(Addr),
    /// Loads until the word holds the value: a poll on memory with no fence. Only the load that
    /// succeeds is part of the trace.
    Await(Addr, u8),
    Submit {
        queue: usize,
        items: Vec<Item>,
    },
    Signal {
        fence: usize,
        value: u64,
    },
    /// Blocks until the fence holds at least the value; an observed completion.
    Wait {
        fence: usize,
        value: u64,
    },
    /// A host write for the guest, made synchronously (a file read, a decompressor).
    HostWrite(Addr, u8),
    /// An asynchronous host write: issued here, landing at any moment before the `IoWait` of
    /// the same number.
    HostWriteAsync {
        io: usize,
        to: Addr,
        value: u8,
    },
    IoWait(usize),
    /// Decommit and recommit the view's pages: it now shows a new, zeroed backing store.
    Remap(usize),
}

impl Cpu {
    /// A one-line label for a schedule.
    pub(crate) fn describe(&self) -> String {
        match self {
            Cpu::Submit { queue, items } => format!("submit {} items to q{queue}", items.len()),
            other => format!("{other:?}"),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    Wait { fence: usize, value: u64 },
    Signal { fence: usize, value: u64 },
    Command(Command),
}

/// A GPU command. A binding covers its whole view, so its may-load range is the view's backing
/// store and its may-store range the same when it is writable.
#[derive(Clone, Debug)]
pub struct Command {
    pub bindings: Vec<Binding>,
    pub ops: Vec<Op>,
}

#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub view: usize,
    pub writable: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Load {
        reg: usize,
        binding: usize,
        word: usize,
    },
    Store {
        binding: usize,
        word: usize,
        value: Val,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum Val {
    Const(u8),
    /// A register plus a constant, wrapping.
    Reg(usize, u8),
}

impl Val {
    pub(crate) fn eval(self, regs: &[u8; REGS]) -> u8 {
        match self {
            Val::Const(v) => v,
            Val::Reg(r, add) => regs[r].wrapping_add(add),
        }
    }
}

/// Values every CPU thread's loads returned, in program order.
pub type Loads = Vec<Vec<u8>>;

pub struct Program {
    pub name: &'static str,
    /// Words per protection unit.
    pub unit: usize,
    /// Initial words of each backing store; all of one length, a multiple of `unit`.
    pub backings: Vec<Vec<u8>>,
    /// The backing store each view shows at the start.
    pub views: Vec<usize>,
    pub threads: Vec<Vec<Cpu>>,
    /// What every legal execution's loads return.
    pub required: Loads,
}

/// A submitted item: the thread, the index of its `Submit`, and the item's index in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ItemRef {
    pub thread: u16,
    pub pc: u16,
    pub index: u16,
}

impl Program {
    pub(crate) fn words(&self) -> usize {
        self.backings[0].len()
    }

    pub(crate) fn item(&self, r: ItemRef) -> &Item {
        match &self.threads[r.thread as usize][r.pc as usize] {
            Cpu::Submit { items, .. } => &items[r.index as usize],
            other => panic!("{}: {other:?} submits nothing", self.name),
        }
    }

    pub(crate) fn queues(&self) -> usize {
        self.cpu()
            .filter_map(|c| {
                if let Cpu::Submit { queue, .. } = c {
                    Some(queue + 1)
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn fences(&self) -> usize {
        let cpu = self.cpu().filter_map(|c| match c {
            Cpu::Signal { fence, .. } | Cpu::Wait { fence, .. } => Some(fence + 1),
            _ => None,
        });
        let gpu = self.items().filter_map(|i| match i {
            Item::Signal { fence, .. } | Item::Wait { fence, .. } => Some(fence + 1),
            Item::Command(_) => None,
        });
        cpu.chain(gpu).max().unwrap_or(0)
    }

    pub(crate) fn ios(&self) -> usize {
        self.cpu()
            .filter_map(|c| {
                if let Cpu::HostWriteAsync { io, .. } = c {
                    Some(io + 1)
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0)
    }

    fn cpu(&self) -> impl Iterator<Item = &Cpu> {
        self.threads.iter().flatten()
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.cpu().flat_map(|c| match c {
            Cpu::Submit { items, .. } => items.as_slice(),
            _ => &[],
        })
    }
}
