# Performance notes for this fork

This fork starts from v1.0.2. Upstream has already measured and fixed most of the hot
spots in its own comments (heap sync, list translation, landing flights, card steps).
The changes here are deliberately small, semantics-preserving and reversible.

## Changed here

### Sends to card memory are spread at 256 KiB instead of 4 MiB

`triton-gpu/src/host/send.rs`: `TRITON_SEND_WIDE_KB` now defaults to **256**, not
unset. A submission's CPU-to-card copies are handed to the six kept `shadow::wide`
helpers from 256 KiB up instead of only above 4 MiB.

The submitting thread was measured upstream at 2.1-2.5 ms a frame moving 33-34 MB in
about 300 runs, with most submissions under 4 MiB and the helpers 85 % idle. This only
changes *which thread does the memcpy*, not the bytes or their order. The existing test
`shadow::card_tests::copies_in_pieces_copy_every_byte` checks that every byte is copied
once for every piece size.

Rollback: set `TRITON_SEND_WIDE_KB=4096` for the old threshold, or `=0` to spread every
nonempty send. An unparsable value keeps the single-threaded path, as before.

### Descriptor fallback returns to its measured defaults

`launcher/Launch.cs` and `Start-Triton.cmd` used to force
`TRITON_PORT_DESCRIPTORS_CHECK=all` and `TRITON_PORT_DESCRIPTORS_EVERY=1`. That rescans
every changed 64 KiB heap page at every sync: roughly 290 pages, 600,000 slots and
15-25 ms a frame on the heap-sync thread in upstream's own measurements. The local run
logged 90 unmarked view records in one minute under that preset. Upstream notes that the
16-page / 8-frame fallback had the same pop-in flicker, so the full scan bought no visible
correctness. Both launchers now explicitly set `CHECK=16` and `EVERY=8`, the code defaults.

Two hot-path costs in the fallback were also removed in `triton-gpu`:

- `port_descriptors.rs`: the miss histogram used to allocate and clone a formatted writer
  string on every miss even when the warning was not sampled. It now keys the histogram by
  instruction pointer and formats a name only for the sampled warning and the once-a-second
  summary.
- `descriptor.rs`: the parallel sync jobs walked `parts.chunks(...).nth(n)` for every job;
  the chunks are now built once and indexed.

Rollback for an A/B of a specific visual problem: set
`TRITON_PORT_DESCRIPTORS_CHECK=all` and `TRITON_PORT_DESCRIPTORS_EVERY=1` before launch.
No frame-time gain is claimed on this machine without a capture.

### Runtime warning noise no longer hides the signal

A live run produced 29 `WARN` lines for the two unknown pipeline-creation slots
(`0x1c8`/`0x218`), 32 unmarked-view fallback lines, one startup memory-pressure line,
one texture re-upload and one host view-heap cap line. None of those paths is safe to
"implement" from the current evidence, so the code now reports them at the right level
without changing what they do:

- `device.rs`: first sight of each unknown slot is `INFO` with its dump; later power-of-two
  samples are `DEBUG`. The methods still return `E_NOTIMPL` and null `out`, as before.
  Returning success without a real pipeline would hand the title stack garbage.
- `port_descriptors.rs`: sampled fallback misses are `DEBUG`; the counters and the
  once-a-second `INFO` summary are unchanged. The fallback still makes the record.
  The writer labels in the log are first faults on a 64 KiB block, not proof of a missed
  record store; the three reported RVAs are ordinary GPR/atomic stores and must not be patched.
- `draw.rs`: a texture that changes after upload is still re-uploaded, but the sampled
  diagnostic is `DEBUG` rather than `WARN`.
- `residency.rs`: the first pressure transition on a 16 GiB host is `INFO`; later
  transitions remain `WARN`. Thresholds, prefetch limits and trimming are unchanged.
- `descriptor/host.rs`: the view-heap cap remains a real correctness limit, but its one
  informative line is `INFO` with `count`, `fitted`, `size`, `null`, `extra` and `raw`.
  Raising `PORTABLE_VIEWS` blindly is not safe: this host's own probe already selected
  1,000,000, and every extra slot costs descriptor heap plus `HostHeap` bookkeeping.

This is log-level cleanup, not a claim that the unknown pipeline methods or the view-heap
cap were fixed. The launcher's Diagnostics panel shows the raw counts so they cannot be
forgotten.

### Pressure-gated snapshot buffer trim

`shadow.rs` keeps up to 512 MiB of already-touched snapshot buffers for reuse. On this
15.3 GiB host the once-a-second sweep was already dropping spare scratch, staging and
idle textures under pressure, but the snapshot pool stayed at its normal cap. The sweep
now drops idle snapshot buffers to 128 buffers / 128 MiB while
`residency::pressured()` or `critical_commit()` is true, and `give_back()` uses the same
cap while pressured so the pool does not immediately refill. Only returned, idle
`Vec<u8>` buffers are dropped: live snapshots, submitted lists and card-buffer policy
are untouched.

Rollback: set `TRITON_SNAPSHOT_TRIM=0`. The diagnostics memory line reports how many
buffers and bytes were dropped under pressure. No FPS gain is claimed without an A/B
capture (`TRITON_RECORD`).

### Project Triton VI rebrand keeps old settings working

The product, docs, launcher, binary and `VICTORY_*` switches are now `Triton` and
`TRITON_*`. A renamed build still accepts old shell variables and `victory.toml`, and
continues to use `%LOCALAPPDATA%\victory\data` for existing saves when there is no new
`triton` folder. Both `.victory-root` and `.triton-root` mark a source tree as off-limits
for caches and game-derived files. The GameInput device tag became six bytes; its fixed
32-byte id now copies `b"triton".len()` bytes, with a test, so the rename cannot panic
while the title starts. Upstream commit attributions in comments keep their original
fork names.

### Setup warns about a full cache drive

`launcher/setup.ps1` now checks the free space on the drive holding `TRITON_CACHE_DIR`
(or the folder pinned in `triton-cache.txt`) before doing the long first build, and
names the file that moves the cache.

### Shader progress window

Removed two dead statements in `triton-gpu/src/preparing.rs` (an unused `mut` and an
assignment that was overwritten before it was read).

### Release codegen tuned for the CPU-bound submission path

`Cargo.toml`: the release profile now uses thin LTO and one codegen unit per crate.
This lets the hot submit/translate functions inline across crate boundaries without
changing behaviour. It makes release builds slower and needs more disk while linking;
on a low-space machine use the checked-in binary or `cargo clean` before rebuilding.

### Fresh-cache warm-up no longer fails before the game starts

`apps/triton/src/warm.rs`: `folder()` used to create `<cache>/shaders`, then return the
sibling `<cache>/pipelines`, which did not exist on a fresh cache. Its first attempt to
open `warm-done.txt` failed with `os error 3`, and the pre-run pipeline warm-up was
silently skipped. Both folders are now created before use, with a regression test
(`warm::tests::a_fresh_cache_creates_the_pipelines_folder`).

### Shader warm-up no longer stalls on a cold shader book

`triton-gpu/src/pipeline/known.rs`: `walk_shaders` used a 37-byte read plus a file seek
for every shader container. On a ~200 MB book that is millions of small I/Os; with eight
warm children doing it at once, all of them sat in `PageIn` and the title never left
"Preparing shaders". It now reads the book once and walks slices, like the pipeline-book
scanner, keeping the same offsets and torn-end rule. `warm::run` also primes that file
once before spawning the children, so their copies come from the OS file cache.

`warm --these 0` went from hanging for 180 s on a cold cache to returning in about 0.5 s
once the file was cached, and reported a real host pipeline (`made 0 ... 1`). A 32-pipeline
warm run then finished cleanly in 65 s (`32 made ... 0 ended their process`), where every
child had previously been killed at 180 s.

On a drive this full, the remaining 1,281 pipelines would still take about 15 minutes to
warm before the title opens. The local launch script therefore sets `TRITON_WARM_FIRST=0`
to skip that blocking window; the game starts immediately and FSR still loads. This is not
a repo default. Warm incrementally later with `triton.exe warm --used --limit 32` while the
game is closed.

### Legacy batch launcher no longer fights the tuned preset

`Start-Triton.cmd` used to set `TRITON_CACHE_DIR=%~dp0cache`, inside the repository;
`Config::cache_subdir` rejects that path through `ensure_outside_repo`, so the script
could fail before the game started. It now defaults to `%LOCALAPPDATA%\Triton\cache`.
Its stale `INDIRECT_WINDOW=1`, `INDIRECT_BATCH=2`, `CARD_AWAKE=1` and `AMBIENT=0.8`
values are aligned with the launcher's measured safe set, DLSS/frame generation are no
longer forced on cards without RTX support, and the remaining preset switches are
spelled out so the script matches `launcher/Launch.cs`. Local overrides in
`triton.local.cmd` still win.

### The launcher reports free space on the cache drive

`launcher/Launch.cs`: the PC-info panel used to report free space on the **game** drive
even when `triton-cache.txt` pinned the cache to a different one. It now computes the
same cache path the run uses and reports that drive's free space.

## GDKs and upscaling

An Xbox GDK is not a performance DLL that can be dropped into a PC build. The public
[Microsoft GDK](https://github.com/microsoft/GDK) is for Win32 PC Game Pass development;
the console extensions (GDKX, Xbox graphics driver and shader compiler) are only under
an NDA Xbox program. The title dump contains `libHttpClient.GDK.dll`, which is an HTTP
client library, not the console game runtime. Replacing Triton's HLE of
`xgameruntime.dll`, `d3d12_xs.dll` and friends with PC GDK binaries would be both
unlicensed for this use and API-incompatible.

The realistic legal boost on cards without RTX/DLSS is AMD FSR. The launcher accepts a
player-supplied PC `amd_fidelityfx_upscaler_dx12.dll` (Settings › Graphics, or
`TRITON_FSR_DLL`). AMD publishes signed binaries in the FidelityFX SDK's
`Kits/FidelityFX/signedbin`. Keep that DLL outside the repository: this project's asset
policy forbids committing vendor binaries. The dump's
`amd_fidelityfx_upscaler_xbox.dll` is the console build and is not that file.

For this machine the DLL was downloaded from AMD's signed v2.4.0 binary to
`D:\Triton\fsr\amd_fidelityfx_upscaler_dx12.dll` (57,664,272 bytes; SHA-256
`AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE`). It is referenced
by launcher settings only; no vendor binary is committed.

A local `Xbox-DEV-2021.04---Microsoft-GDK-QFE-5-10.0.19041.6129` download was inspected.
It is `MicrosoftGDK` (the PC Game Pass SDK), not `GDKX` (the console extensions), and its
tools ZIPs are truncated. The valid docs ZIP contains only `GDK.chm` and `readme.txt`.
Nothing from it is usable as a Triton runtime or committed here.

### PC FSR4 ACO fallback no longer terminates the title

With that PC FidelityFX DLL, this build can fail to deserialize its FSR4 ACO compute
pipeline cache (`0x80004001`), fall back to NewBE, and then reach a stock-title watchdog
trap. The first local run ended with `0xc0000005` at
`triton-image-b99f876b74d4a77f.dll+0x2215c35` (a write to address 0); the title's own crash
log showed the same RVA together with the ACO fallback messages for `FFX_FSR4_PASS_21` and
the RCAS passes. With the first two traps patched, the next run reached `+0x23cf683`, the
`"GPU Loc Sig"` callback in the same watchdog path.

`apps/triton/src/fsr4_fallback.rs` adds an **opt-in** patch: with
`TRITON_FSR4_FALLBACK=1`, all seven verified poison writes are replaced with NOPs before
the image is mapped:

| RVA | Site |
|---|---|
| `0x2215c35` | First FSR4 fallback trap |
| `0x2215da9` | Second FSR4 fallback trap |
| `0x23cf683` | `"GPU Loc Sig"` watchdog callback |
| `0x258b000` | Standalone watchdog callback |
| `0x29e0880` | Standalone watchdog callback |
| `0x390e0c0` | Standalone watchdog callback |
| `0x402ac70` | Standalone watchdog callback |

Every fall-through lands on an instruction boundary and reaches ordinary code. The second
NOP deliberately covers `xor eax,eax` because that fall-through uses EAX as a loop counter.
The retail build hash and the exact stock bytes at all seven sites are checked before
anything is written, so another build or already-patched image is refused. Patched images
go to `<cache>/images/fsr4-fallback/...` so they cannot collide with an unpatched copy of
the same build. The launcher preset and `Start-Triton.cmd` leave this at `0`; the local
launch script turns it on because it uses the PC DLL. To go back to the stock fail-fast,
leave the variable unset or set it to `0`.

This avoids the observed crash sites, not the fallback itself: picture quality and frame
time after NewBE takes over are not claimed as measured. A FidelityFX DLL/config that does
not emit the ACO deserialization error remains the cleaner fix if one is available.

## Other knobs worth knowing

These are upstream switches; the defaults are the result of upstream measurements and
were **not** changed here. Full descriptions live beside their definitions.

| Variable | Default | Note |
|---|---|---|
| `TRITON_HEAP_SYNC_ASIDE` | on | Heap-record sync on its own thread; in front cost 13 ms a frame. |
| `TRITON_HEAP_SYNC_AHEAD` | on | Reuses a round begun after the lists were submitted; saves 2.6-3.6 ms a frame. |
| `TRITON_HEAP_SYNC_EARLY` | `4` ms | A round made while the title is still recording; `0` disables. |
| `TRITON_INDIRECT_BATCH` | `1` | `2` batches dispatches too; upstream leaves it off until a title's waits are known. |
| `TRITON_SEND_BAR` | off | Faster card copies, but 8-9 ms a frame on the submitting thread; a loss while the card waits. |
| `TRITON_CARD_BUFFERS_MB` | unset | The launcher's "Save video memory" sets 1024 for small cards. |
| `TRITON_SNAPSHOT_TRIM` | on | Drops idle snapshot reuse buffers under host memory pressure; `0` keeps the old cap. |

Do not change several at once. Each new variable should be A/B tested against the
unchanged build on the same hardware.

A static audit of upstream comments and measurements found **no further default worth
flipping on this hardware**. The strongest evidence says the card, not the submit
thread's efficiency, often sets the frame rate, so upstream's other wins are conditional.
These switches are deliberately left alone:

| Variable | Why not |
|---|---|
| `TRITON_SEND_BAR=1` | Card copies get faster, but the submitting thread goes from 3 to 8-9 ms. Wrong side of the bottleneck. |
| `TRITON_CARD_WINDOWS_MB=3072` | Took a 16 GB card over budget; dangerous on 6 GB. |
| `TRITON_LIST_IDLE_WHOLE=1` | Faster, but about 0.7 GB more shared memory on small hosts. |
| `TRITON_INDIRECT_WINDOW=1` | Produced visible patches in one upstream A/B; dispatch waits are unresolved. |
| `TRITON_CARD_AWAKE=1` | Measured slower when the card is busy; safe launcher preset has it off. |
| `TRITON_EARLY_ALL=1` | Makes all ~84,000 pipelines inside the title; ends in the driver compiler. |

The launcher's already-enabled `PRELUDE_WIDE`, `WIDE_HELP`, `CARD_STEPS_LEAN`,
`CARD_STEPS_BESIDE`, `MERGE_ONCE` and `CARD_SEND_ONE_EXECUTE` came from a measured team
set (12.1 to 13.9 fps on a different CPU/GPU). They are kept as the tuned preset, but
not claimed as measured on this GTX 1660 SUPER.

## Measuring on your own machine

1. Build the diagnostics binary:
   `cargo build --locked --profile diag -p triton --features diagnostics`.
2. Use F10's counter and the `linetime` "ms PER FRAME" line to see which part of the
   submitting thread is bound. `copystat` prints the copy-back breakdown.
3. For card-side work, record one frame with `TRITON_RECORD` (see `docs/REPLAY.md`)
   and compare experiments with `triton replay <folder> --compare ...`, using the
   median of several loops.

## Building on a low-space drive

A plain `cargo test --all-targets` produced 4.1 GB of artifacts here and failed while
linking with `no space on device` / `LNK1318`. To test with a nearly full C:, clear the
old artifacts first and leave out debug info and incremental state:

```powershell
cargo clean                       # then restore the checked-in target\release\triton.exe
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
cargo test --workspace --all-targets
```

This is a build-environment issue, not a runtime change. Debug info is only needed for
symbol-level crash reports; when C: is this full, build with
`CARGO_PROFILE_RELEASE_DEBUG=0` and a `CARGO_TARGET_DIR` on another drive. The checked-in
binary was built that way, so it has no PDB; the manifest's `line-tables-only` setting
still applies to builds with enough space.

## Limits of this fork's testing here

`cargo check --workspace --all-targets` and the workspace tests were run on a
Ryzen 5 5600G with a GTX 1660 SUPER and a nearly full system drive. The live run's stdout
and stderr logs were used to find the descriptor-fallback cost, the repeated texture
re-uploads and the FSR4 crash, but no `TRITON_RECORD` capture or A/B frame-time run was
completed, so **no frame-time gain is claimed**. The send change is justified by the
upstream measurement and the byte-equivalence test; the descriptor change is justified by
upstream's own 15-25 ms measurement and the absence of a visual benefit there. This GPU has
no RTX/DLSS support, and the FidelityFX upscaler needs a PC
`amd_fidelityfx_upscaler_dx12.dll` supplied by the player; the dump's
`amd_fidelityfx_upscaler_xbox.dll` is not that file.
