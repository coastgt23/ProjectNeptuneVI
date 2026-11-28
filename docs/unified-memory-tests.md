# Unified memory: witnesses, tools and what they found

Status 2026-11-27, on the Neptune 1.0 base at `7f8167d`. Contract and rules:
`unified-memory.md`. On this branch: the reference model (`crates/victory-memory-model`) and
the host mechanism matrix probe (`crates/victory-gpu/src/inplace/matrix.rs`). Neither changes
what `victory.exe` does: the model is a crate of its own, and the probe is a test. The fake
backend and the census were built and run on build m (pv `2080222`) and are not ported to this
base yet ("Not on this base yet"). Their findings on build m are below, each with what this
base changes about it. What this base's own counters and checks say on an RTX 2080 Ti:
"Measured on this base".

## Witnesses

Each is a race-free guest program with one required result. Write it against the reference
model first, then run it through every backend. `wait` and `signal` are fence operations; F, D
and K are fences.

| Id | Program | Required | Catches |
|----|---------|----------|---------|
| W1 | Five words on one protection unit, in one bound range. The GPU increments words 1 to 4. After submission the CPU stores word 5. | after the fence all five hold | a whole-range readback restoring word 5 |
| W1b | W1 with the GPU's words on both sides of the CPU's: the GPU increments words 1, 2, 4 and 5; after submission the CPU stores word 3. | after the fence all five hold | a write-back of the stretch from the GPU's first changed word to its last, with word 3 as read before the CPU's store. The model delivers in one step, so only a backend can fail it |
| W2 | W1, gated. GPU: wait(F), increment 1 to 4, signal(D). CPU: store word 5, signal(F), wait(D). | completes; all five hold | a store fault that waits for the GPU. Passing W1 by serialising hides this |
| W3 | x = y = 0. GPU: wait(F), y = x, x = 0, signal(D). CPU: x = 1, signal(F), wait(D), load x and y. | (0, 1) | upload only at submission (y = 0); merge against a stale ancestor (x = 1) |
| W4 | A GPU command stores a payload, then a flag; the queue then waits on K. The CPU polls the flag in memory with no fence, loads the payload, signals K. The GPU signals D. | completes; the payload is seen with the flag | publication only at observed completion (deadlock); a copy taken while the command stores (flag without payload) |
| W5 | Probe, bounded. One dispatch stores a payload and a flag, then polls an acknowledgement word for a fixed number of iterations. The CPU polls the flag and stores the acknowledgement. | recorded, not pass or fail | visibility and progress in mid-dispatch |
| W6 | Store through view A of a section. The GPU consumes it and stores a distinct result. Load through view B after the fence. | B sees the result | tracking by address instead of by backing |
| W7 | A host file read, synchronous and then asynchronous, lands in a tracked range. A covered GPU reader follows. | the reader sees the file's bytes | host writes that never fault |
| W8 | Decommit and recommit at one address between two uses. | the second use sees the new bytes | a stale mapping generation; pinned pages |
| W9 | Queues A and B store to separate words of one range; B is gated. The CPU observes A's fence, loads A's word, signals B's gate, observes B's fence, loads B's word. | both words are seen | one version for all queues |
| W10 | Any witness, with host arena bases varied between runs. | identical guest observations | host addresses leaking into guest bytes |
| W11 | W3 with an earlier writer of the range on another queue, not yet delivered when F is signalled: it stores z = 1, signal(D1). The CPU also waits on D1 and loads z. | (0, 1, 1) | an ancestor that does not advance at a publication while an earlier writer is undelivered (x = 1) |
| W12 | Two flights on one queue each clear x and fill it again with the same value, as a counter is. x = 2. GPU: x = 0, x = 1, signal(D1); behind it x = 0, x = 1, signal(D2). CPU: wait(D2), load x. | 1 | a fetch torn by a later flight: the first flight's fetch runs while the second stores, and the second's compare against the first's end flags nothing (x = 0) |

W5 never loops without a bound: a hung dispatch resets the display driver.

## Tools on this branch

| Tool | Command (PowerShell, repository root) | Success | Answers |
|---|---|---|---|
| reference model | `cargo test --locked -p victory-memory-model` | `16 passed`, no GPU, under a second | whether a publication machine meets the contract on each witness, under every schedule |
| matrix, software adapter | `cargo test --locked -p victory-gpu --lib inplace::matrix` | `warp_matrix_answers_every_cell_and_the_control_works ... ok` | that the probe itself works; WARP passes every cell |
| matrix, this PC's card | `$env:VICTORY_INPLACE_TEST_CARD = '1'` (or `'2'`), then `cargo test --locked -p victory-gpu --release --features diagnostics --lib card_matrix -- --nocapture` | one `cell \| use \| candidate \| legal \| works \| cost` line per cell, then the witnesses | which ways this card can read and write bytes the CPU also stores, and at what cost |

The matrix on the card: 1 turns the D3D12 debug layer on, which gives the legal answers (it
needs the Windows optional feature "Graphics Tools"); 2 turns it off and gives the costs. Run
it alone, not beside a run of the title: it takes the machine-wide mutex `VictoryGpu` first and
gives up after 10 minutes. It uses synthetic bytes in its own heaps and queues and touches
nothing of a title's. Results from another card are wanted, a card with `GPU_UPLOAD` heaps
above all: the RTX 2080 Ti refuses them.

### The reference model

- `guest.rs` is the guest's one memory; `allowed` enumerates every result a program may give.
  `machine.rs` is the contract's machine over split copies, in four variants; `check` explores
  every schedule and reports unexplained traces, deadlocks, broken machine invariants and
  logged races, each with the first schedule that reached it.
- Payload bytes take values from {0, 1, 2}, so restored values occur. A word is one byte and a
  binding covers its whole view.
- Each "Catches" entry above is a `Mutant`: a machine with that bug, tested to fail the
  witness that names it in the way the entry predicts (twelve of them).
- A new witness goes into `witnesses.rs` with its required loads;
  `every_witness_allows_only_its_required_result` shows the guest model gives it exactly one
  result. A new bug class gets a `Mutant` and a test that names its witness and its failure.
- shortcut: a poll records only the load that succeeds, so a value shown and then taken back
  is caught only by a later load.

## Host mechanism matrix

2026-11-25, NVIDIA GeForce RTX 2080 Ti, driver 32.0.16.2101, Windows 11 build 26200, 16 MiB a
use, GPU costs the best of five timed runs after 300 ms of warm-up. Each cell reads legal
(debug layer silent, or its error); works; cost.

| Use | `OpenExistingHeapFromAddress` | `…Address1` | `…FileMapping` | custom write-back heap | `GPU_UPLOAD` | explicit copies |
|---|---|---|---|---|---|---|
| vertex, index, shader resource, copy source and destination | silent; yes; 9.3 to 13.3 GB/s | the same | the same | the same | refused | silent; yes; 102 to 274 GB/s |
| constants, 64 KiB; indirect arguments | silent; yes; 9 to 10 µs; 4 to 5 µs | the same | the same | the same | refused | 5 µs; 4 µs |
| unordered-access store | silent; yes; 0.1 GB/s at 16 B a thread, 13.1 at 4 B | the same | the same | the same | refused | 482 GB/s |
| CPU load after a fence | silent; yes; 24 to 27 GB/s | the same | the same | the same | refused | 2.5 GB/s with its readback copy |
| a second queue copies out while the first waits | silent; yes; 10.0 to 10.5 GB/s | the same | the same | the same | refused | 11.0 GB/s |
| decommit and recommit | no: error 87 while the heap stands | no inside the part, yes outside | yes, by unmapping and mapping the view | yes (Evict, MakeResident) | refused | yes; the copy is stale until the next upload |
| largest heap | 4 GiB − 64 KiB | 4 GiB − 64 KiB | 4 GiB − 64 KiB | 4 GiB − 64 KiB | refused | 4 GiB, the run's cap |

- `GPU_UPLOAD`: `OPTIONS16.GPUUploadHeapSupported` is false and creation returns
  `E_INVALIDARG`.
- W1 to W4 pass on the four shared candidates, and W6 through two views of a file mapping.
- W5: the CPU sees the GPU's flag mid-dispatch on all four. The GPU sees the CPU's store only
  through `globallycoherent` loads on an opened heap (at the first poll), never on the custom
  heap and never with atomic polls. Exchange inside a dispatch stays unsupported.
- A copy into the card's memory pays for itself after 1.1 passes over the bytes.
- The three openings are documented as diagnostic heaps "not intended for general use", and a
  heap opened on an address freezes its pages.

## Found on build m, and what this base changes

The fake backend runs the model's programs through the tracker's own code (`Shadow` over host
arenas, the write-watch journal, the guards over two views of a section) behind a fake GPU, and
follows what the host and the queues do around it step by step. Its explorer runs every
schedule up to reordering of steps that commute. The census (`VICTORY_CENSUS`) recorded what
the tracker saw of a run, with no byte of the title, and `victory memory-census` printed answers
per range. Measured on build m, RTX 2080 Ti, with that build's play set and with a control set
(`VICTORY_RELAY=2`, `VICTORY_CARD_BUFFERS_MIN_MB=16`, `VICTORY_CARD_BUFFERS_MB=512`,
`VICTORY_TEXTURE_ROOM_PERCENT=97`).

| Finding on build m | On this base |
|---|---|
| W1 to W4, W6 to W9 (W8 with its store after the remap), W11, W10 and 40 generated programs pass under the default order | not run here |
| W1b fails: the relay's merge read word 3 as 0, the CPU stored 1, and the write-back of the whole stretch put 0 back. Writing back only the card's runs passes it; through the kernel that cost 4.5 times the frame time, by plain copies 8 percent with the control set and nothing seen under the play set | closed by reading, not by a witness: what shaders wrote reaches title memory only through `put_changed` (the relay's merge and both card merges), and with the safe copy on, the default, it stores the dwords that differ and no other byte. `VICTORY_EXACT_BACK=0` restores the whole stretch. Without the safe copy a piece of more than 64 runs has them joined over gaps of 32 bytes, where the old race is left |
| W8 without a store after the remap fails: nothing tells a copy of a remap, so it keeps the old word. No mapping generations | no generations here either (read, not run). A remap tells no copy: it drops the range's guards, and the copy reads the pages again when the journal next says they were written. A write-back takes no lock that keeps a remap out; it looks at the change counter again only after a store has failed, so a remap that ends between its read and its store, on pages that stay mapped, is not seen. No test remaps between a submission and its landing |
| under `VICTORY_THIN=1` the submit thread could lose its wake-up (`release_held`'s try-lock with `AGAIN`), and a race-free program stalls. A fix was searched to its end in a model of the handoff | that path is gone: `release_held` is one mutex again, and submissions go through the line of `queue/behind.rs` (on with `VICTORY_THIN=1`). Read: its thread looks at the line again every millisecond while an entry stands at a wait, so a lost wake-up costs a millisecond and cannot stall it. A wait not met at a present is forced and counted on the frame line: 0 in every run below |
| The title looks at fences in memory and waits on none through a queue (618 polls, no event, for 6,837 fence moves) | a monitor of observed completion has to take a fence move as observed |
| Both sides store into 735 of 3,370 card copies under the play set (106 copies with the control set): twins and differences are the common path. One 182.5 MB buffer took 22,923 faulting CPU stores under submissions that may store into it | the same title; not measured here |
| 947 of 1,204 windows were remapped after a submission used them, yet of 515,000 to 556,000 remaps a run none fell on bytes a submission in the air may store | the same title; not measured here |
| In 1,438,060 merged stretches (71 GB) `VICTORY_MERGE_RACE=1` saw no title byte put back to an older value, and none in nine play-set runs | the counter is not on this base. It was a lower bound: it missed a store that landed while the write-back ran |

## Measured on this base

2026-11-27, NVIDIA GeForce RTX 2080 Ti (11 GB), driver 32.0.16.2101, a 12-core AMD processor,
Windows 11 build 26200. The switch set of `Play-Neptune.cmd` as it was before `d1bd8a74`
(the card-awake workload on, no windows on the card), Series S unless said. Hands-off
runs of 240 s in two scenes: a room at the story's start, read from 170 s, and a save in the
city, read from 100 to 195 s. One switch a run; every run ended by the window's close.

- **With the defaults of `d1bd8a74` the thread that prepares submissions is at its limit
  too.** The city, with `VICTORY_INDIRECT_BATCH=2`, `VICTORY_UNWATCHED_UNDER=1` and
  `VICTORY_FETCH_CHECK=1` beside the set above as the control; two runs are compared second by
  second inside bands of draws a frame, as the idle camera cuts at other moments in each run.
  `VICTORY_CARD_AWAKE=turns`, on and off every 20 s in one run: 106.3 ms a frame with the
  workload and 92.3 without, slower with it in 10 of 12 pairs of neighbours. With it off,
  `VICTORY_CARD_WINDOWS_MB=3072` and the seven switches `Play-Neptune.cmd` names with them:
  88.8 to 65.6 ms a frame at 6,000 to 8,500 draws and 104.0 to 79.3 at 11,000 and more, the
  card 89 percent busy and that thread busy 59 of 64 ms. Not run with them: the room, Series
  X. What follows is of the set before.
- **The card is the bound.** By the card's clock it has work of ours queued 92 to 98 percent of
  a frame in both scenes and on both consoles (medians: the room 54 to 91 ms a frame on Series
  S by the run, and 136 on Series X; the city 97 to 100 and 135). The thread that prepares
  submissions waits for it 16 to 72 ms a frame, mostly with 256 lists in the air. Time saved
  on the CPU's side of unified memory does not reach the frame rate on this card. It would
  where that thread is the bound.
- **A run's level is its own.** The medians of 15 room runs span 53.5 to 91.0 ms a frame, with
  switches or none: a run holds one level from 120 s and most step up near 185 s. Two switches
  looked 15 to 30 percent better by pairs of runs and were not. Compare a switch inside one
  run: `VICTORY_AB=<seconds>,<switch>` flips it at presents and logs each phase.
- **`VICTORY_INDIRECT_BATCH=2` takes load off the card.** Indirect executions are a third of
  the card's time (next item). Flipped every 20 s in one room run (the hook is in `draw.rs`,
  diagnostics builds): 75.0 ms a frame with it against 81.8 without over 13 phases, 8 percent
  less, the lower one in every pair of neighbours. No indirect execution is dropped, and the
  two frames looked at are clean. With `VICTORY_INDIRECT_WINDOW=1` beside it the picture is
  mottled in flat patches. Whether the title waits for a dispatch in a way the switch does
  not see is the open question its comment names.
- **The title's commands on the card** (`VICTORY_GPU_TIMING=1` with `VICTORY_D3D12_DRED=1`, the
  room, each command timed alone): 85 ms a frame, of it 3,044 dispatches 52 ms, 4,627 indirect
  executions 26.5 ms, draws of every kind 4.5 ms. No pipeline stands out: the heaviest takes
  6 ms in 204 dispatches, every other under 1.5 ms. The layer's own lists (compare, hash and
  pair passes, sends, fills) are not in that count ("Open work", A).
- **A range in memory that is not write-watched settled the flights.** In the room one range
  of 8 bytes that shaders are declared to write lies in such memory. `merge_under_writes` had
  no journal for it and left the caller to wait: 0.85 settles a frame, 9 to 23 ms a frame of
  the thread that prepares submissions. `VICTORY_UNWATCHED_UNDER=1` (off by default) compares
  such a range, up to 64 KiB a look, with its reference, as watched pages are compared. One
  run switched it every 20 s (`VICTORY_AB`): with it no settle for that reason against 0.82 to
  0.92 a frame, the thread's wait for landings 22 to 33 ms against 34 to 48, and the title's
  bytes there never differed (0 changed runs). The frame time did not move, the card being the
  bound. The city has no such range, and the switch changed nothing there.
- **Fetches torn by a later flight** (`VICTORY_FETCH_CHECK=1`, the room): of 1,186 pieces fetched
  a frame, 5.4 were not what their flight ended with (10 at most), and each was found whole at
  its next fetch. The check costs nothing the runs' spread shows. Off, as by default, such a piece
  stays in title memory and in the CPU's side whenever the next flight's compare does not flag
  it. W12 is that hazard in the model.
- **Older values sent up** (`VICTORY_UPCOPY_CHECK=1`, the room; not a timed run):
  - At sends, 1.8 pieces a frame put an older value over words the card had written: 14,400
    words a frame, in 59 of 70 seconds, nearly all in one buffer of 25 MB whose ranges shaders
    are declared to write, fetched a frame before.
  - At rest, 45 pieces of one buffer of 8 MB (562,000 words) differ from the CPU's side at every
    one of 16 looks. Title memory is as the CPU's side, and no shader is declared to write the
    buffer: something writes it through a view nobody declared, and it never comes down.
  - 16 refreshes a frame read title memory that flights in the air may write.
  - No copy held for unchanged was stale.
- **Issue #25's two changes, timed in the room.** Three rounds of builds in turn, each run a
  process of its own with a cache of its own and the same save; a run's value is the median
  of 120 to 185 s, given here as the mean of the runs and their range. A compiler ran beside
  two runs, for 10 s of one here and 90 s of one of the held series below; that one reads as
  its arm's other two.
  - Stale page epochs scanned once a range: no line of the refresh parts from the build before
    it on two runs (the submitting thread's planning 1.25 and 1.35 ms a frame, the write watch
    on all threads 5.81 and 5.72). The gain the offline timing below shows is not resolved in
    a run.
  - Concurrent byte writes kept during exact copy-back cost landing time: merging what was
    fetched takes 39.3 ms a frame on all landing threads where it took 28.0, and 11.0 on the
    landing thread where it took 8.0, in every pair of runs and outside both ranges. The frame
    time stays inside the runs' spread, the card being the bound: 78.1 ms (74.4 to 80.2) with
    both changes, 75.0 (69.8 to 78.0) with neither.

## Offline checks of the production tracker

`safecopy::tests::a_title_byte_stored_after_the_merge_read_survives` makes the destination
read-only, changes a neighbouring byte on the first write fault and resumes the production
merge. Both writers' bytes must survive. `fragmented_copy_back_preserves_intervening_cpu_bytes`
checks 128 separated writes against the same snapshot. Run it with `VICTORY_SAFE_COPY=0` in a
fresh process to exercise the kernel fallback. These tests use the default exact copy-back.
Full W1b coverage through the submission and fence paths remains in package 3.

Run `cargo test --release --locked -p victory-gpu --lib what_partial_word_merges_cost -- --ignored --nocapture`
to compare landing costs by write pattern. The fixture alternates values on hot 4 KiB pages.
Fully changed words take a vector store. Discontiguous changes within one aligned word use
compare/exchange to preserve concurrent writes to the other bytes. The kernel fallback writes
separate changed runs. Its separate system calls do not publish a mixed word atomically.
In seven paired release runs (median nanoseconds per page), changing one byte every 64 bytes
cost 262 before and 286 after. Changing bytes 0 and 2 in every word cost 114 before and 974
after. What a frame of the room pays is under "Measured on this base"; which of these patterns
it lands is not sampled on this base.

`shadow::stale_tests` checks never-copied pages and compares the ordered journal scan with
the per-page rule across 23,040 combinations of ranges and write epochs. To time the production
refresh on a 174 MiB copy with 40 overlapping declarations and 12 dirty pages, run
`cargo test --release --locked -p victory-gpu --lib bytes_under_overlapping_ranges -- --ignored --nocapture`.
With `VICTORY_LIGHT_REFRESH=1`, the median of 12 paired process runs was 81 µs on `ad00fe42`
and 58 µs with the ordered scan. Each process reports its best of 30 refreshes.

## Not on this base yet

Both findings the fake made on build m are closed on this base by other means (the table
above), and it has copies in the PC's memory only, where this base makes card copies from 64
KiB. So its port is not the next step: the checks' findings above are ("Open work", B and C).

- The fake backend (`shadow/fake.rs`, its explorer and tests, a `#[cfg(test)]` stop inside
  `Shadow::relay_merge`). Built against this base it first stops at two `watch` calls this base
removed, and it follows build m's
  `Host::submit`, `relay_land`, `release_held` and the play set of `neptune/play.ps1` step by
  step, and this base rewrote those: late waits in stages, the relay's copy, card steps, the
  `behind` lane, `Play-Neptune.cmd`'s switches. Porting it is reading them again and writing
  down the order they give. A fake that follows an order the code no longer has passes for the
  wrong reason.
- The census, its reader and its replay on the fake: single-line hooks in `watch.rs`,
  `host.rs`, `queue.rs`, `fence.rs`, `shadow.rs`, `inplace.rs` and `texback.rs`, placed again in
  the rewritten files, after the fake.
- Issue #28's series (landing store masks sampled, deferred descriptor work bound to its heap,
  card-copy publication ordered before overlapping writers, queue value waits after the last
  overlapping writer, flight retention traced, descriptor heaps kept through deferred fills):
  held. Built on this base it slows the room on Series S by 22 percent, in every pair of
  three rounds and outside both ranges: 95.6 ms a frame (93.8 to 97.8) against 78.1 (74.4 to
  80.2), measured as issue #25's changes above.
  - The card is no longer the bound: busy 76.5 percent of a frame where it was 97, while the
    submitting thread is busy 96 ms of a frame where it was 66.5. It waits 45.5 ms a frame in
    5.3 waits for producer snapshots of overlapping pieces and 9.4 ms for unknown destinations.
  - The settles for title memory changed under shader writes (13.3 ms a frame) and for lists
    in the air (5.0) are gone.
  - Fills into descriptor slots planned for the card fall from 8,698 a frame to 33, so
    `VICTORY_CARD_STEPS_LEAN` with `VICTORY_CARD_STEPS_BESIDE` moved nothing (96.7 ms against
    95.6).
  - Not measured: which commit of the series costs the time, the city, Series X, and what the
    ordering commits do to the counts of `VICTORY_UPCOPY_CHECK` and `VICTORY_FETCH_CHECK`
    above.

## Open work

| # | Package | Done when |
|---|---------|-----------|
| A | What the layer's own lists cost the card: timestamps around the sends, the compare, hash and pair passes and the fills. `VICTORY_CARD_SPANS` stamps whole submissions, `VICTORY_GPU_TIMING` the title's commands | their ms a frame on a card that is the bound; then whether the 435 compare and 167 hash passes of a frame want joining |
| B | The older values sent up: which sends carry them and by which path, then a witness (W1 in the direction up: the CPU stores word 5, and the send of its piece puts words 1 to 4 back) | the check counts none, or the path is named with its consumer |
| C | The buffer no shader is declared to write: which view stores into it | the view is declared, or the bytes are shown never to be read by the title |
| 3 | The fake backend on this base: the order of `Host::submit`, the landing and `release_held` read again, the play order from `Play-Neptune.cmd` | every witness runs; W1b's result under `VICTORY_EXACT_BACK` on and off |
| 3d | Card copies on the fake: the card's arena, the send order, the compare, `card_merge` and `card_merge_relay` as they are | W1b is shown kept or lost on a card copy |
| 4 | The census on this base, then the hooks not built: stages that read memory by address, buffers picked by heap index, a list's wait for a memory value, textures, CPU loads | the per-range answers exist and replay through the fake |
| 5 | In-run checker: the model live over metadata at every draw, a content check sampled at the consuming draw, one seeded fault per rule | W1, W2 and W3 pass on the real backend; each injected fault is caught at its consuming draw, naming the missed publication |
| 6 | Bring-up range by range on the placements the matrix allows | each class runs with the checker reporting no mismatch |
| 7 | Mapping generations on submitted work, and a race log at copy-back | W8 without a store after the remap passes; a seeded race is logged with its range and producers |
| 8 | Raw-address accesses (the page directory) without lost first accesses; address-bearing records; a shader audit | no access is lost; W10 passes on the title's consumers |
| 9 | Textures: the in-tile map proved and checked against landmarks and an outside reference, then retile before a raw alias loads | landmarks and the reference agree |
