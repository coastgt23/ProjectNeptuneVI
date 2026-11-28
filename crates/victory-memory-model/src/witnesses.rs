//! The witnesses of `docs/unified-memory-tests.md` that need no GPU and no host arenas:
//! W1, W1b, W2 to W4, W6 to W9, W11 and W12. Each is a race-free guest program with one required
//! result; W5 is a hardware probe and W10 varies host arena bases, which only a backend has.

use crate::program::{Binding, Command, Cpu, Item, Op, Program, Val, at};

fn writable(view: usize) -> Binding {
    Binding {
        view,
        writable: true,
    }
}

fn command(bindings: &[Binding], ops: Vec<Op>) -> Item {
    Item::Command(Command {
        bindings: bindings.to_vec(),
        ops,
    })
}

fn load(binding: usize, word: usize) -> Op {
    Op::Load {
        reg: 0,
        binding,
        word,
    }
}

fn store(binding: usize, word: usize, value: Val) -> Op {
    Op::Store {
        binding,
        word,
        value,
    }
}

fn signal(fence: usize, value: u64) -> Item {
    Item::Signal { fence, value }
}

fn wait(fence: usize, value: u64) -> Item {
    Item::Wait { fence, value }
}

/// Words 0 to 3 of view 0, each incremented by the GPU.
fn increment_four() -> Vec<Op> {
    (0..4)
        .flat_map(|w| [load(0, w), store(0, w, Val::Reg(0, 1))])
        .collect()
}

/// Five words on one protection unit, in one bound range. The GPU increments words 0 to 3;
/// after submission the CPU stores word 4. Catches a whole-range readback restoring word 4.
pub fn w1() -> Program {
    const D: usize = 0;
    let mut cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![command(&[writable(0)], increment_four()), signal(D, 1)],
        },
        Cpu::Store(at(0, 4), 1),
        Cpu::Wait { fence: D, value: 1 },
    ];
    cpu.extend((0..5).map(|w| Cpu::Load(at(0, w))));
    Program {
        name: "W1",
        unit: 5,
        backings: vec![vec![0; 5]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1; 5]],
    }
}

/// W1 with the GPU's words on both sides of the CPU's: five words on one protection unit, in
/// one bound range. The GPU increments words 0, 1, 3 and 4; after submission the CPU stores word
/// 2, inside the stretch from the first word the GPU changed to the last. Catches a write-back of
/// that stretch with word 2 as read before the CPU's store landed (`Shadow::relay_merge` in
/// `victory-gpu`). No mutant here: the model delivers in one step, so nothing lands between a
/// delivery's read and its write.
pub fn w1b() -> Program {
    const D: usize = 0;
    let ops = [0, 1, 3, 4]
        .into_iter()
        .flat_map(|w| [load(0, w), store(0, w, Val::Reg(0, 1))])
        .collect();
    let mut cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![command(&[writable(0)], ops), signal(D, 1)],
        },
        Cpu::Store(at(0, 2), 1),
        Cpu::Wait { fence: D, value: 1 },
    ];
    cpu.extend((0..5).map(|w| Cpu::Load(at(0, w))));
    Program {
        name: "W1b",
        unit: 5,
        backings: vec![vec![0; 5]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1; 5]],
    }
}

/// W1 behind a guest wait: the CPU stores word 4 before it signals the GPU's gate. Catches a
/// store fault that waits for the GPU; passing W1 by serialising hides that.
pub fn w2() -> Program {
    const F: usize = 0;
    const D: usize = 1;
    let mut cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![
                wait(F, 1),
                command(&[writable(0)], increment_four()),
                signal(D, 1),
            ],
        },
        Cpu::Store(at(0, 4), 1),
        Cpu::Signal { fence: F, value: 1 },
        Cpu::Wait { fence: D, value: 1 },
    ];
    cpu.extend((0..5).map(|w| Cpu::Load(at(0, w))));
    Program {
        name: "W2",
        unit: 5,
        backings: vec![vec![0; 5]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1; 5]],
    }
}

/// x = y = 0. GPU: wait(F), y = x, x = 0, signal(D). CPU: x = 1, signal(F), wait(D), load x and
/// y. Catches upload only at submission (y = 0) and a merge against a stale ancestor (x = 1).
pub fn w3() -> Program {
    const F: usize = 0;
    const D: usize = 1;
    let (x, y) = (0, 1);
    let ops = vec![
        load(0, x),
        store(0, y, Val::Reg(0, 0)),
        store(0, x, Val::Const(0)),
    ];
    let cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![wait(F, 1), command(&[writable(0)], ops), signal(D, 1)],
        },
        Cpu::Store(at(0, x), 1),
        Cpu::Signal { fence: F, value: 1 },
        Cpu::Wait { fence: D, value: 1 },
        Cpu::Load(at(0, x)),
        Cpu::Load(at(0, y)),
    ];
    Program {
        name: "W3",
        unit: 2,
        backings: vec![vec![0; 2]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![0, 1]],
    }
}

/// A command stores a payload, then a flag; its queue then waits on K. The CPU polls the flag
/// with no fence, loads the payload and signals K. Catches publication only at observed
/// completion (a deadlock) and a copy taken while the command stores (a flag without its
/// payload).
pub fn w4() -> Program {
    const K: usize = 0;
    const D: usize = 1;
    let (payload, flag) = (0, 1);
    let ops = vec![
        store(0, payload, Val::Const(2)),
        store(0, flag, Val::Const(1)),
    ];
    let cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![command(&[writable(0)], ops), wait(K, 1), signal(D, 1)],
        },
        Cpu::Await(at(0, flag), 1),
        Cpu::Load(at(0, payload)),
        Cpu::Signal { fence: K, value: 1 },
        Cpu::Wait { fence: D, value: 1 },
    ];
    Program {
        name: "W4",
        unit: 2,
        backings: vec![vec![0; 2]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1, 2]],
    }
}

/// A store through view A of a backing store; the GPU, bound through view B, consumes it and
/// stores a distinct result; the CPU loads it through B after the fence. Catches tracking by
/// address instead of by backing store.
pub fn w6() -> Program {
    const D: usize = 0;
    let (a, b) = (0, 1);
    let ops = vec![load(0, 0), store(0, 1, Val::Reg(0, 1))];
    let cpu = vec![
        Cpu::Store(at(a, 0), 1),
        Cpu::Submit {
            queue: 0,
            items: vec![command(&[writable(b)], ops), signal(D, 1)],
        },
        Cpu::Wait { fence: D, value: 1 },
        Cpu::Load(at(b, 1)),
    ];
    Program {
        name: "W6",
        unit: 2,
        backings: vec![vec![0; 2]],
        views: vec![0, 0],
        threads: vec![cpu],
        required: vec![vec![2]],
    }
}

/// A host file read lands in a tracked range, first synchronously and then asynchronously; a
/// covered GPU reader follows each. Catches host writes that are never reported.
pub fn w7() -> Program {
    const D: usize = 0;
    let reader = |from: usize, to: usize| {
        command(
            &[writable(0)],
            vec![load(0, from), store(0, to, Val::Reg(0, 1))],
        )
    };
    let cpu = vec![
        Cpu::HostWrite(at(0, 0), 1),
        Cpu::Submit {
            queue: 0,
            items: vec![reader(0, 1), signal(D, 1)],
        },
        Cpu::Wait { fence: D, value: 1 },
        Cpu::Load(at(0, 1)),
        Cpu::HostWriteAsync {
            io: 0,
            to: at(0, 2),
            value: 2,
        },
        Cpu::IoWait(0),
        Cpu::Submit {
            queue: 0,
            items: vec![reader(2, 3), signal(D, 2)],
        },
        Cpu::Wait { fence: D, value: 2 },
        Cpu::Load(at(0, 3)),
    ];
    Program {
        name: "W7",
        unit: 4,
        backings: vec![vec![0; 4]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![2, 3]],
    }
}

/// The same view used by the GPU before and after a decommit and recommit of its pages.
/// Catches a stale mapping generation and pages pinned across the remap.
pub fn w8() -> Program {
    const D: usize = 0;
    let copy = || {
        command(
            &[writable(0)],
            vec![load(0, 0), store(0, 1, Val::Reg(0, 0))],
        )
    };
    let cpu = vec![
        Cpu::Store(at(0, 0), 1),
        Cpu::Submit {
            queue: 0,
            items: vec![copy(), signal(D, 1)],
        },
        Cpu::Wait { fence: D, value: 1 },
        Cpu::Load(at(0, 1)),
        Cpu::Remap(0),
        Cpu::Store(at(0, 0), 2),
        Cpu::Submit {
            queue: 0,
            items: vec![copy(), signal(D, 2)],
        },
        Cpu::Wait { fence: D, value: 2 },
        Cpu::Load(at(0, 1)),
    ];
    Program {
        name: "W8",
        unit: 2,
        backings: vec![vec![0; 2]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1, 2]],
    }
}

/// Queues A and B store to separate words of one range; B is gated. The CPU observes A's
/// fence, loads A's word, opens B's gate, observes B's fence, loads B's word. Catches one
/// version for all queues.
pub fn w9() -> Program {
    const FA: usize = 0;
    const FB: usize = 1;
    const G: usize = 2;
    let (qa, qb) = (0, 1);
    let cpu = vec![
        Cpu::Submit {
            queue: qa,
            items: vec![
                command(&[writable(0)], vec![store(0, 0, Val::Const(1))]),
                signal(FA, 1),
            ],
        },
        Cpu::Submit {
            queue: qb,
            items: vec![
                wait(G, 1),
                command(&[writable(0)], vec![store(0, 1, Val::Const(1))]),
                signal(FB, 1),
            ],
        },
        Cpu::Wait {
            fence: FA,
            value: 1,
        },
        Cpu::Load(at(0, 0)),
        Cpu::Signal { fence: G, value: 1 },
        Cpu::Wait {
            fence: FB,
            value: 1,
        },
        Cpu::Load(at(0, 1)),
    ];
    Program {
        name: "W9",
        unit: 2,
        backings: vec![vec![0; 2]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1, 1]],
    }
}

/// W3 with an earlier writer of the range in flight on another queue when the gate opens.
/// GPU A: z = 1, signal(D1). GPU B: wait(F), y = x, x = 0, signal(D2). CPU: x = 1, signal(F),
/// wait(D2), wait(D1), load x, y and z. Catches an ancestor that does not advance at a
/// publication while an earlier writer is undelivered (x = 1).
pub fn w11() -> Program {
    const D1: usize = 0;
    const F: usize = 1;
    const D2: usize = 2;
    let (x, y, z) = (0, 1, 2);
    let gated = vec![
        load(0, x),
        store(0, y, Val::Reg(0, 0)),
        store(0, x, Val::Const(0)),
    ];
    let cpu = vec![
        Cpu::Submit {
            queue: 0,
            items: vec![
                command(&[writable(0)], vec![store(0, z, Val::Const(1))]),
                signal(D1, 1),
            ],
        },
        Cpu::Submit {
            queue: 1,
            items: vec![wait(F, 1), command(&[writable(0)], gated), signal(D2, 1)],
        },
        Cpu::Store(at(0, x), 1),
        Cpu::Signal { fence: F, value: 1 },
        Cpu::Wait {
            fence: D2,
            value: 1,
        },
        Cpu::Wait {
            fence: D1,
            value: 1,
        },
        Cpu::Load(at(0, x)),
        Cpu::Load(at(0, y)),
        Cpu::Load(at(0, z)),
    ];
    Program {
        name: "W11",
        unit: 3,
        backings: vec![vec![0; 3]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![0, 1, 1]],
    }
}

/// Two flights on one queue each clear x and fill it again with the same value, as a counter
/// is. x = 2. GPU: x = 0, x = 1, signal(D1); behind it x = 0, x = 1, signal(D2). CPU: wait(D2),
/// load x. Catches a fetch for the first flight taken while the second stores, which the
/// second's compare against the first's end leaves in place (x = 0).
pub fn w12() -> Program {
    const D1: usize = 0;
    const D2: usize = 1;
    let x = 0;
    let flight = |fence: usize| Cpu::Submit {
        queue: 0,
        items: vec![
            command(
                &[writable(0)],
                vec![store(0, x, Val::Const(0)), store(0, x, Val::Const(1))],
            ),
            signal(fence, 1),
        ],
    };
    let cpu = vec![
        flight(D1),
        flight(D2),
        Cpu::Wait {
            fence: D2,
            value: 1,
        },
        Cpu::Load(at(0, x)),
    ];
    Program {
        name: "W12",
        unit: 1,
        backings: vec![vec![2]],
        views: vec![0],
        threads: vec![cpu],
        required: vec![vec![1]],
    }
}

pub fn all() -> Vec<Program> {
    vec![
        w1(),
        w1b(),
        w2(),
        w3(),
        w4(),
        w6(),
        w7(),
        w8(),
        w9(),
        w11(),
        w12(),
    ]
}
