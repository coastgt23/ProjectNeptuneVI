# Unified memory: the contract a translation must meet, and the machine that meets it

Status 2026-11-27. The contract and the machine are modelled and checked against the
witnesses in `crates/victory-memory-model` (no GPU). The host mechanism matrix ran on an
RTX 2080 Ti on 2026-11-25. Host API behaviour stated here is recalled unless the last section
marks it measured. The contract was written from first principles, without reading the
implementation. The witnesses, the tools that check a build against the contract, and where
the running tracker departs from it: `unified-memory-tests.md`.

## The problem

On the console the CPU and the GPU address one physical memory. The title stores bytes through
plain pointers and a GPU command loads them when it executes; GPU stores come back through the
same pointers. No map, flush or copy call marks either direction. A discrete host GPU has its
own memory, so each such access needs memory both processors reach, or a copy at the right
moment.

One shared backing gives byte identity. Visibility, ordering, atomicity and progress each need
their own guarantee. This document states them once, for shared buffers, replicated buffers
and texture aliases alike.

## Terms

- Backing range: bytes named by backing store and offset, never by guest address. Guest
  addresses are views; two views of one store are aliases.
- Mapping generation: a counter per view that changes on unmap, remap, and decommit followed by
  recommit. A record that names an old generation is stale.
- Producer: one source of stores. The CPU is one producer: every guest thread, plus host code
  that writes for the guest (file reads, decompression, API shims). Each GPU queue is its own.
- May-load, may-store: the byte ranges a command's bindings let it read or write. An upper
  bound on what it does.
- Protection unit: the granularity at which CPU stores are detected, one page of one view.
- Publication: making one producer's stores present on another side, by a copy or by sharing.
- Gated work: commands queued behind a guest wait whose fence is not yet signalled.
- Replica: a read-only GPU copy of CPU-produced bytes. Home: the one place a range is written.
- Twin: a private copy of a protection unit as it was at the last publication.

## Contract

Guest edges are the only ordering a title can rely on. Ordering is transitive across them.

| Edge | Guarantee |
|------|-----------|
| submission | CPU stores made before a command list is submitted are visible to its commands |
| signal to wait | work queued behind a wait sees every store the signaller made before the signal; the signaller is the CPU or another queue |
| observed completion | once the guest observes a fence value (poll, event or wait), stores by the commands that value covers, on that queue only, are visible to CPU loads |
| query result | only the ordering the query's own contract grants |
| queue order | commands on one queue take effect in order |

Safety. One execution of the guest model must explain the whole observed trace: every value
returned to a CPU load, and every GPU load that reaches a later observation. An execution is
an interleaving of loads and stores that respects the edges, in which each load returns the
latest store before it. Checking each load against its own set of allowed values is too weak.
A flag that changes once from 0 to 1 allows either value to either of two ordered loads, and
never the pair 1 then 0.

A command is not one instant. Its loads and stores happen anywhere between the edge that
released it and its completion, so a command that loads early and stores late is a legal
execution. The model schedules loads and stores inside a command separately only for ranges
the census marks as exchanged in mid-command. Elsewhere a command is one step, which keeps the
model small.

Progress, checked separately. Where the guest model guarantees that a wait returns or a polled
value is eventually seen, the host must too. Two consequences: stores of a command that has
completed on the host become visible to CPU loads in bounded time, whether or not the guest
has observed a fence; and no fault handler or publication step waits on gated work.

Not promised until the census shows a need: atomics across processors, and visibility in the
middle of a command. Sharing physical pages settles neither.

## The machine

State per backing range:

- `cpu_epoch`, which advances when a CPU store is detected after the last publication to the
  GPU.
- Per queue: the last submitted command that may store to the range, the last that completed
  on the host, the last the guest observed, and the last whose stores reached the CPU copy.
- Per GPU copy: the `cpu_epoch` it holds.
- A twin per protection unit, only while a CPU store and an undelivered may-store overlap.

One CPU version and one GPU version are not enough. A fence on one queue says nothing about
another queue's stores (witness W9).

Rules:

1. Order decides when there is order. At an edge that covers an access, the reader's side
   holds every store the edge covers before the access can happen: CPU to GPU at submission
   and at a signal, for the ranges the released commands may load or store; GPU to CPU at
   observed completion. Publish only what the edge covers.
2. Agreement advances at every publication. The common ancestor is the last publication,
   never the original. Otherwise a store that restores the ancestor's value leaves no
   difference, and the other side's stale value comes back (witness W3).
3. Bytes decide only when there is no order. When the CPU and a queue both hold undelivered
   stores to one protection unit and no edge orders them, reconcile at the next covering edge
   by difference from the twin. A byte one side changed moves. A byte both changed is a
   conflict: check whether the guest uses atomics there; if not, log a guest race with the
   range and both producers, and let the publishing side win.
4. A fault is a request for bytes, not an edge. A load fault delivers the stores of
   host-completed commands that have not been copied yet, and otherwise returns the current
   bytes. A store fault may wait for writers that are running or runnable, and takes their
   bytes. When a writer is gated the handler proceeds at once, and the CPU's unit is published
   when the signal arrives. Waiting on gated work deadlocks a race-free guest (witness W2).
5. Delivery is of whole commands. Never copy a range while a command is storing to it: the
   copy is not a point in time, and a flag can arrive without its payload. A running writer is
   not gated, so waiting for it is safe.
6. A whole-unit upload is safe only when the CPU copy holds the current version of every byte
   in the unit. "Only the CPU wrote this epoch" does not establish that.
7. Host writes for the guest are CPU stores at the moment the bytes land. For asynchronous I/O
   that is completion, for the bytes actually written. They do not fault, so the code that
   makes them reports them.
8. A publication commit is protected against stores through every alias. Protect, then copy;
   a store between computing a difference and applying it is otherwise lost.
9. Translated records never overwrite guest bytes ("Translated representations").

Two mechanisms are left open. Each has a constraint it must meet.

- Publishing into gated work (W3). Either hold work behind an unsignalled guest wait on the
  CPU side and submit it, preceded by its publications, when the signal arrives; or publish
  from a second queue that then releases a host fence. The first adds a CPU round trip to
  waits that another queue signals. Choose by the matrix's legality column and measured
  latency. Measured: both are legal and work on the card. A copy queue copies 16 MiB out of
  every candidate in about 1.6 ms while the first queue waits. W2 and W3 complete when the CPU
  signals the gate.
- The snapshot a delivery reads (rules 4 and 5). Either a copy queued directly behind the
  writer on its own queue, which is an exact prefix and precedes any later guest wait; or a
  late copy taken only when no writer of the range is running.

## Placements

The rules cost different amounts depending on where a range lives. Choose per range and epoch
from the census, and change on repeated evidence, not on one touch.

| Access pattern | Placement | Cost of publication |
|----------------|-----------|---------------------|
| any, where a shared mechanism passes its probes | shared backing: one copy both processors reach | none at completion edges; mid-command visibility is measured, never assumed |
| CPU publishes, GPU reads repeatedly | read-only VRAM replica tagged with the `cpu_epoch` it holds | one upload per changed epoch, against re-reading system memory across the bus on every pass |
| GPU owns, CPU sometimes inspects | VRAM home; read back a delivered version on request | one readback per inspection; one inspection does not move the range |
| CPU and GPU store to separate bytes of one protection unit | split ownership where the ranges separate; otherwise twins and differences | a twin and a difference per edge |
| a flag or atomic exchanged inside one dispatch | direct sharing only with a documented host guarantee, or the protocol translated explicitly | unknown; not built until the census finds one |
| control | explicit copies: GPU-local buffer, upload, readback | every edge copies; stays selectable per range |

Exclusive ownership comes before twins and differences. With rule 4 it passes both five-word
witnesses by serialising a running writer and never waiting on a gated one. Build the merge
when a trace shows ownership losing data, blocking progress, or costing a measured amount
worth removing.

## Translated representations

Addresses. Shaders are assumed to reach memory through bound resources. That is unverified:
audit the guest shader form for effective addresses loaded from memory, flat memory operations
and descriptors assembled in registers. A real shader pointer lowers to a bound arena plus a
byte offset.

Addresses stored in memory are read by fixed-format consumers: indirect-argument buffers whose
signature carries buffer views or root addresses, ray-tracing instance lists, shader-table
local arguments, and descriptor memory if the console lets a title copy descriptors as bytes
(unverified). For each, build a host-form record in scratch storage after its last producer,
on the CPU when the CPU produced it and in a compute pass when the GPU did. Guest memory keeps
the guest's pointer bits, because another alias may load, compare or copy them. Translation is
one addition per arena, valid for one mapping generation, which must outlive the submitted
work.

Acceleration structures are built on the host and differ in size from the guest's. A reference
resolves by guest object and generation, through a lookup table when the GPU produced the
list. Structures loaded prebuilt from disk could not be consumed; the census looks for them.

Textures. The console's texel layout is not one the host samples, so a host image is a derived
view of guest bytes. It stays authoritative through GPU-only uses. Before a raw guest alias
loads those bytes, retile the affected data and leave padding and neighbouring bytes as they
were. The map is defined per plane, block and sample.

## Decisions and confidence

| Decision | Confidence | What would change it |
|----------|------------|----------------------|
| causal publication with versions per producer is the foundation | high | nothing measured can; W3 and W9 are race-free programs |
| faults request bytes and never wait on gated work | high | nothing; W2 |
| delivery is of whole commands | high | nothing; W4 |
| shared backing wherever it meets the contract | high as a rule. On the RTX 2080 Ti the three openings and a custom write-back heap pass every use and W1 to W4 and W6. The openings are documented for diagnostics only, and no heap reaches 4 GiB | a driver that refuses the openings |
| read-only replicas for repeatedly read data | high: measured, a copy into the card's memory pays for itself after 1.1 passes | a measured bus cost below one upload |
| exclusive ownership before twins and differences | medium | a trace where ownership loses data, blocks progress or costs measurably |
| no support for exchange inside a dispatch | medium | the census finding one |
| texture validation by proof, landmarks and an outside reference | medium | the layout not being the affine family |
| source hardware is a tie-breaker only | medium | a disputed behaviour and a way to run code there |

## Recalled, and what the matrix found

The host mechanism matrix ran on the RTX 2080 Ti on 2026-11-25 (`unified-memory-tests.md`,
"Host mechanism matrix"). Bullets not marked as measured remain recalled.

- The three openings are documented as diagnostic heaps: confirmed. Microsoft's pages call each
  a "special-purpose diagnostic heap", and say such heaps "are not intended for general use".
  On the card every use works and the debug layer is silent. Measured on the software adapter
  (`inplace.rs`, module comment): a buffer in such a heap needs `ALLOW_CROSS_ADAPTER`, a
  texture must be row-major with one level, and a tile mapping into the heap removes the device.
- A heap opened from an address locks its pages. While it stands, `VirtualFree` and
  `VirtualProtect` on them fail with error 87 and its views cannot be unmapped. A decommit
  fails rather than leaving the GPU on the old pages. The card agrees.
- `OpenExistingHeapFromAddress` takes only an allocation's base. `OpenExistingHeapFromAddress1`
  takes a part from any 4 KiB page, as small as 4 KiB. In both, every page must be committed
  with one protection.
- A heap opened from a file mapping is the section and survives its views being unmapped,
  moved or protected; the card agrees. It needs `SEC_COMMIT`, and `xmem` makes the page pool
  with `SEC_RESERVE`.
- Measured: no opening and no CPU-visible custom heap reaches 4 GiB; 4 GiB − 64 KiB opens. A
  page pool larger than that must be cut into several heaps, and no placed buffer crosses from
  one to the next.
- `MEM_WRITE_WATCH` is not available on mapped views. The running code relies on this and
  guards physical-page views instead (`watch.rs`, module comment).
- A kernel write into a protected page fails the call and does not reach a fault handler.
  The running code assumes so and knows no system call that writes into a guarded block.
- A custom heap in system memory with write-back CPU pages has no resource-state restriction:
  confirmed for buffers in every use. It is not coherent inside a dispatch, though. In W5 the
  GPU's polls of such a heap never saw a CPU store, while polls of an opened heap saw one at
  the first poll.
- `D3D12_HEAP_TYPE_GPU_UPLOAD`: this card reports `GPUUploadHeapSupported=false` and creation
  fails with `E_INVALIDARG`. Microsoft's spec states no Resizable BAR requirement, so why this
  card refuses is not established; that the bar is the cause is recalled. CPU loads from such
  pages could not be measured. Loads from the write-combined pages of an UPLOAD heap ran at
  0.2 GB/s.
- Placed buffers align to 64 KB. A buffer has one state for its whole length. Microsoft's
  aliasing rules confirm that of overlapping placed resources only one may be used at a time.
- Measured: GPU loads and copies across the bus run at 13 GB/s on every shared candidate. A
  copy into the card's memory pays for itself after 1.1 passes. Shader stores into shared pages
  cost 13 GB/s at 4 B a thread and 0.1 GB/s at 16 B a thread.
