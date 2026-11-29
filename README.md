# Triton 1.0

Runs an Xbox Series title on Windows from your own dump.
This repository contains no game files, code or assets.

## Run

Double-click `Triton-Launcher.cmd`. The first time it installs what building needs and is missing (the
.NET 8 SDK, Rust, the Visual Studio C++ build tools: winget asks before each), builds the game and the
launcher (several minutes), then opens the launcher. After that it opens straight away. Pick your dump's `game_scarlett_master.exe` and the Triton folder (this one), press Play.
Fast is Series S with the title's own resolution and upscaler; Sharp is Series X. The first run translates
shaders and makes pipelines: a black screen and stutter for a few minutes (or press Warm shaders first).
The home screen's Diagnostics card shows the live run log, warning counts, FSR state and process health;
Refresh, Copy summary and Open logs are there too. Older `VICTORY_*` settings and `victory.toml` still work
when the Triton names are unset.
The cache is kept in `%LOCALAPPDATA%\Triton\cache`; to keep it elsewhere (C: full), put the folder on
the first line of a `triton-cache.txt` beside `Triton-Launcher.cmd`. A `triton.exe` built outside this
folder (`CARGO_TARGET_DIR`): put its folder on the first line of a `triton-build.txt` beside
`Triton-Launcher.cmd`; that build is used and nothing is built here.

- F10 shows and hides the performance counter, F12 saves a screenshot.
- Upscaler: the title's FidelityFX upscaler needs a PC `amd_fidelityfx_upscaler_dx12.dll` of your own
  (Settings > Graphics > Upscaler DLL). On an NVIDIA RTX card, Settings > Graphics also offers DLSS
  upscaling and DLSS Frame Generation (2x on RTX 40, up to 6x on RTX 50); their DLLs are NVIDIA's, fetched
  only when you press "Get NVIDIA's files" (NVIDIA's Streamline SDK v2.14.16 from NVIDIA's GitHub, 276 MB;
  10 to 67 MB kept in `%LOCALAPPDATA%\Triton\streamline`, each DLL only if signed by NVIDIA Corporation).
- Keyboard prompt icons: with keyboard and mouse on, the launcher makes them at Play from your own
  `data.rpf` and a Windows font (`%LOCALAPPDATA%\Triton\input_icons_kbm.gfx`, the same file
  `tools\gfx_input_icons.py` makes) and passes `TRITON_REPLACE_STREAMS=data.rpf@293433344=<it>`.
  Settings > Controls takes a `.gfx` of your own instead.
- Keyboard and mouse: W A S D move, mouse looks, C or the left button is the right trigger (accelerate),
  E or the right button the left trigger. On by default while no controller is connected; Settings >
  Controls > Keyboard and mouse turns it off (`TRITON_KEYBOARD=0`: a controller only).

## Where it stands

Ryzen 5 5600 / RTX 5070, 7-minute runs at about 9,000 draws a frame: 8.9 fps median, 6.1 fps in the
slowest tenth. The thread that prepares submissions bounds the frame; the CPU is full while the card waits.

This fork's performance changes, the switches they rely on and how to measure them are in
[docs/PERFORMANCE.md](docs/PERFORMANCE.md).

---

| Item                        | Detail                                                                                                                                                               |
|-----------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Project                     | Project Triton VI v1.0.2 (source archive; codename "Triton")                                                                                                       |
| Purpose                     | Runs an Xbox Series title on Windows from the user's own game dump, using HLE / translation (loads native x86-64 title code, re-implements console APIs on Windows). |
| Languages                   | Rust workspace (edition 2024, rust-version 1.88) + C# .NET 8 launcher with HTML/JS/CSS UI                                                                            |
| License                     | GPL-3.0-or-later                                                                                                                                                     |
| Archive size (uncompressed) | 22,290,908 bytes (about 22 MB)                                                                                                                                       |
| Game content in repo?       | None, per README and asset policy (see Key Points for exceptions)                                                                                                    |
| User supplies               | game_scarlett_master.exe and game data from their own dump                                                                                                           |
| Modes                       | Fast = Series S resolution and upscaler; Sharp = Series X                                                                                                            |
| Upscaling                   | FidelityFX (user-supplied DLL); DLSS and DLSS Frame Generation on NVIDIA RTX (2x on RTX 40, up to 6x on RTX 50)                                                      |
| Hotkeys                     | F10 toggles performance counter; F12 saves screenshot                                                                                                                |
| Input                       | Keyboard and mouse on by default when no controller is connected                                                                                                     |
| Reported performance        | Ryzen 5 5600 / RTX 5070, 7-minute runs, ~9,000 draws/frame: 8.9 fps median, 6.1 fps slowest tenth                                                                    |
| Bottleneck                  | Thread that prepares submissions bounds the frame; CPU full while GPU waits                                                                                          |
| First run                   | Black screen and stutter for several minutes while shaders and pipelines are translated and cached                                                                   |
| Cache location              | %LOCALAPPDATA%\Triton\cache (override via triton-cache.txt)                                                                                                        |

---

| Type                                                                                                          | Component                 | Role                                                                                                                                                        | Files | Size (bytes) |
|---------------------------------------------------------------------------------------------------------------|---------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------|-------|--------------|
| Crate                                                                                                         | triton-core              | Config, asset-policy guard, logging                                                                                                                         | 5     | 16,080       |
| Crate                                                                                                         | triton-pe                | Read-only PE32+ and import-library analysis                                                                                                                 | 5     | 57,419       |
| Crate                                                                                                         | triton-loader            | Prepares, maps and starts the title image; TLS redirection, crash reporter, threads                                                                         | 19    | 275,367      |
| Crate                                                                                                         | triton-hle               | Console API implementations (XGameRuntime, XMem, DirectStorage, GameInput, saves, audio, offline networking, DLSS, FidelityFX) and host pass-through policy | 39    | 908,634      |
| Crate                                                                                                         | triton-gpu               | Translates D3D12.X objects, command lists and GPU memory to host D3D12; replay/recording, Streamline, shader cache, timeline profiling                      | 108   | 4,777,440    |
| Crate                                                                                                         | triton-shader            | Translates Xbox native GPU shaders (GFX10 ISA) to host shaders via SSA IR, EXEC removal, resource tracing                                                   | 41    | 2,033,469    |
| Crate                                                                                                         | triton-formats           | GPU texture layouts/detiling, BCPack texture codec, XMA audio codec                                                                                         | 8     | 285,537      |
| Crate                                                                                                         | triton-pipeline          | Converter trait and content-addressed cache                                                                                                                 | 3     | 9,093        |
| Crate                                                                                                         | triton-game              | Title-specific formats, build identities, hooks                                                                                                             | 3     | 9,699        |
| Crate                                                                                                         | triton-memory-model      | Memory-model witnesses and tests                                                                                                                            | 8     | 70,516       |
| App/Other                                                                                                     | triton (app)             | CLI front end: run, census, translate, replay, inspect, warm                                                                                                | 12    | 155,604      |
| App/Other                                                                                                     | xtask                     | Asset-policy check and git hooks                                                                                                                            | 3     | 14,341       |
| App/Other                                                                                                     | hle-probe fixture         | Stand-in "title" (own code) for loader tests                                                                                                                | 4     | 4,771        |
| App/Other                                                                                                     | launcher                  | C# .NET 8 launcher: dump/play/settings, shader warm-up, save manager, key icons, NVIDIA file fetch; Windows and Linux hosts                                 | 29    | 1,878,199    |
| App/Other                                                                                                     | docs                      | Architecture, asset policy, replay, unified-memory design and tests                                                                                         | 5     | 61,859       |
| App/Other                                                                                                     | tools                     | gfx_input_icons.py builds keyboard prompt icons from the user's own data.rpf                                                                                | 2     | 28,080       |
|                                                                                                               | Total (listed components) |                                                                                                                                                             | 294   | 10,586,108   |
|                                                                                                               |                           |                                                                                                                                                             |       |              |
| Note: file counts and sizes were measured from the extracted archive (hardcoded values); totals are formulas. |                           |                                                                                                                                                             |       |              |

---

| Order | Source                                                | Notes                                                                              |
|-------|-------------------------------------------------------|------------------------------------------------------------------------------------|
| 1     | Our implementation in triton-hle::modules            | Always wins                                                                        |
| 2     | Host's own function                                   | Only if HostPolicy allows that DLL                                                 |
| 3     | Export of a DLL the title ships beside its executable | Mapped like the executable; only DLLs neither of the above serves                  |
| 4     | Generated stub that names the import when called      | --unimplemented trap breaks into debugger and aborts; zero logs once and returns 0 |

---

| Topic                | Detail                                                                                                                                                                        |
|----------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Asset policy         | "Rule #1": no game assets or derived data in the repo. Documented exceptions: bcpack-tables.bin (~78 KB BCPack format tables) and two shared starter saves (launcher/saves/). |
| Prebuilt binary      | target/release/triton.exe (~11.6 MB, PE32+ Windows x86-64 console) is included despite the "src" label. Identified by file type only; not run or inspected further.          |
| Saves                | Starter saves "Mandy" and "Jasons" appear in the archive without a .zip extension, though the saves README calls them .zip files. They are user-made saves, not game assets.  |
| Largest source files | triton-shader/src/emit/lower.rs (~634 KB), triton-gpu/src/host.rs (~529 KB), triton-gpu/src/watch.rs (~254 KB), triton-gpu/src/shadow.rs (~292 KB).                       |
| Build                | Triton-Launcher.cmd installs .NET 8 SDK, Rust and VS C++ build tools via winget (with prompts), builds game and launcher, then opens the launcher.                           |
| NVIDIA files         | Streamline SDK v2.14.16 (276 MB download from NVIDIA's GitHub; 10-67 MB kept); each DLL used only if signed by NVIDIA Corporation.                                            |
