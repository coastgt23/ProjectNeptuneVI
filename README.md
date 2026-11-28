# Neptune 1.0

Runs an Xbox Series title on Windows from your own dump.
This repository contains no game files, code or assets.

## Run

Double-click `Neptune-Launcher.cmd`. The first time it installs what building needs and is missing (the
.NET 8 SDK, Rust, the Visual Studio C++ build tools: winget asks before each), builds the game and the
launcher (several minutes), then opens the launcher. After that it opens straight away. Pick your dump's `game_scarlett_master.exe` and the Neptune folder (this one), press Play.
Fast is Series S with the title's own resolution and upscaler; Sharp is Series X. The first run translates
shaders and makes pipelines: a black screen and stutter for a few minutes (or press Warm shaders first).
The cache is kept in `%LOCALAPPDATA%\Neptune\cache`; to keep it elsewhere (C: full), put the folder on
the first line of a `neptune-cache.txt` beside `Neptune-Launcher.cmd`. A `victory.exe` built outside this
folder (`CARGO_TARGET_DIR`): put its folder on the first line of a `neptune-build.txt` beside
`Neptune-Launcher.cmd`; that build is used and nothing is built here.

- F10 shows and hides the performance counter, F12 saves a screenshot.
- Upscaler: the title's FidelityFX upscaler needs a PC `amd_fidelityfx_upscaler_dx12.dll` of your own
  (Settings > Graphics > Upscaler DLL). On an NVIDIA RTX card, Settings > Graphics also offers DLSS
  upscaling and DLSS Frame Generation (2x on RTX 40, up to 6x on RTX 50); their DLLs are NVIDIA's, fetched
  only when you press "Get NVIDIA's files" (NVIDIA's Streamline SDK v2.14.16 from NVIDIA's GitHub, 276 MB;
  10 to 67 MB kept in `%LOCALAPPDATA%\Neptune\streamline`, each DLL only if signed by NVIDIA Corporation).
- Keyboard prompt icons: with keyboard and mouse on, the launcher makes them at Play from your own
  `data.rpf` and a Windows font (`%LOCALAPPDATA%\Neptune\input_icons_kbm.gfx`, the same file
  `tools\gfx_input_icons.py` makes) and passes `VICTORY_REPLACE_STREAMS=data.rpf@293433344=<it>`.
  Settings > Controls takes a `.gfx` of your own instead.
- Keyboard and mouse: W A S D move, mouse looks, C or the left button is the right trigger (accelerate),
  E or the right button the left trigger. On by default while no controller is connected; Settings >
  Controls > Keyboard and mouse turns it off (`VICTORY_KEYBOARD=0`: a controller only).

## Where it stands

Ryzen 5 5600 / RTX 5070, 7-minute runs at about 9,000 draws a frame: 8.9 fps median, 6.1 fps in the
slowest tenth. The thread that prepares submissions bounds the frame; the CPU is full while the card waits.

