# Performance notes for this fork

This fork starts from v1.0.2. Upstream has already measured and fixed most of the hot
spots in its own comments (heap sync, list translation, landing flights, card steps).
The changes here are deliberately small, semantics-preserving and reversible.

## Changed here

### Sends to card memory are spread at 256 KiB instead of 4 MiB

`victory-gpu/src/host/send.rs`: `VICTORY_SEND_WIDE_KB` now defaults to **256**, not
unset. A submission's CPU-to-card copies are handed to the six kept `shadow::wide`
helpers from 256 KiB up instead of only above 4 MiB.

The submitting thread was measured upstream at 2.1-2.5 ms a frame moving 33-34 MB in
about 300 runs, with most submissions under 4 MiB and the helpers 85 % idle. This only
changes *which thread does the memcpy*, not the bytes or their order. The existing test
`shadow::card_tests::copies_in_pieces_copy_every_byte` checks that every byte is copied
once for every piece size.

Rollback: set `VICTORY_SEND_WIDE_KB=4096` for the old threshold, or `=0` to spread every
nonempty send. An unparsable value keeps the single-threaded path, as before.

### Setup warns about a full cache drive

`launcher/setup.ps1` now checks the free space on the drive holding `VICTORY_CACHE_DIR`
(or the folder pinned in `neptune-cache.txt`) before doing the long first build, and
names the file that moves the cache.

### Shader progress window

Removed two dead statements in `victory-gpu/src/preparing.rs` (an unused `mut` and an
assignment that was overwritten before it was read).

## Other knobs worth knowing

These are upstream switches; the defaults are the result of upstream measurements and
were **not** changed here. Full descriptions live beside their definitions.

| Variable | Default | Note |
|---|---|---|
| `VICTORY_HEAP_SYNC_ASIDE` | on | Heap-record sync on its own thread; in front cost 13 ms a frame. |
| `VICTORY_HEAP_SYNC_AHEAD` | on | Reuses a round begun after the lists were submitted; saves 2.6-3.6 ms a frame. |
| `VICTORY_HEAP_SYNC_EARLY` | `4` ms | A round made while the title is still recording; `0` disables. |
| `VICTORY_INDIRECT_BATCH` | `1` | `2` batches dispatches too; upstream leaves it off until a title's waits are known. |
| `VICTORY_SEND_BAR` | off | Faster card copies, but 8-9 ms a frame on the submitting thread; a loss while the card waits. |
| `VICTORY_CARD_BUFFERS_MB` | unset | The launcher's "Save video memory" sets 1024 for small cards. |

Do not change several at once. Each new variable should be A/B tested against the
unchanged build on the same hardware.

## Measuring on your own machine

1. Build the diagnostics binary:
   `cargo build --locked --profile diag -p victory --features diagnostics`.
2. Use F10's counter and the `linetime` "ms PER FRAME" line to see which part of the
   submitting thread is bound. `copystat` prints the copy-back breakdown.
3. For card-side work, record one frame with `VICTORY_RECORD` (see `docs/REPLAY.md`)
   and compare experiments with `victory replay <folder> --compare ...`, using the
   median of several loops.

## Building on a low-space drive

A plain `cargo test --all-targets` produced 4.1 GB of artifacts here and failed while
linking with `no space on device` / `LNK1318`. To test with a nearly full C:, clear the
old artifacts first and leave out debug info and incremental state:

```powershell
cargo clean                       # then restore the checked-in target\release\victory.exe
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
cargo test --workspace --all-targets
```

This is a build-environment issue, not a runtime change. Debug info is only needed for
symbol-level crash reports; the checked-in release binary keeps its `line-tables-only`
debug setting.

## Limits of this fork's testing here

`cargo check --workspace --all-targets` and the workspace tests were run on a
Ryzen 5 5600G with a GTX 1660 SUPER and a nearly full system drive. No game capture or
diagnostics log was available, so **no frame-time gain is claimed**. The send change is
justified by the upstream measurement and the byte-equivalence test, not by a local
benchmark. This GPU has no RTX/DLSS support, and the FidelityFX upscaler needs a PC
`amd_fidelityfx_upscaler_dx12.dll` supplied by the player; the dump's
`amd_fidelityfx_upscaler_xbox.dll` is not that file.
