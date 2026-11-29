@echo off
rem Starts Triton with the current safe tuned set. The cache is kept OUTSIDE this
rem repository (config rejects a repo-local cache); set TRITON_GAME_DIR and, on a
rem non-RTX card, TRITON_FSR_DLL in triton.local.cmd beside this file. Logs stay here.
setlocal EnableExtensions DisableDelayedExpansion
for /f "tokens=1 delims==" %%v in ('set TRITON_ 2^>nul') do set "%%v="
if exist "%~dp0triton.local.cmd" call "%~dp0triton.local.cmd"
if not defined TRITON_GAME_DIR set "TRITON_GAME_DIR=%~dp0..\GTA6.Xbox.v1.0.2.1"
if not exist "%TRITON_GAME_DIR%\game_scarlett_master.exe" (
  echo Set TRITON_GAME_DIR in triton.local.cmd to your own dump folder with game_scarlett_master.exe.
  pause & exit /b 2
)
set "runner=%~dp0target\release\triton.exe"
if not exist "%runner%" (
  echo Build the game first: cargo build --release -p triton
  pause & exit /b 2
)
if not defined TRITON_CACHE_DIR set "TRITON_CACHE_DIR=%LOCALAPPDATA%\Triton\cache"
if not defined TRITON_REPLACE_STREAMS if exist "%~dp0mods\input_icons_kbm.gfx" set "TRITON_REPLACE_STREAMS=data.rpf@293433344=%~dp0mods\input_icons_kbm.gfx"
if not defined TRITON_STREAMLINE_DIR set "TRITON_STREAMLINE_DIR=%~dp0target\release\streamline"
rem Series S by default: the dump and the low-VRAM path. DLSS/frame generation are NOT
rem enabled here; set TRITON_DLSS and TRITON_FRAMEGEN in triton.local.cmd only on an
rem RTX card. On other cards set TRITON_FSR_DLL to a PC amd_fidelityfx_upscaler_dx12.dll
rem that you supply outside the repository.
if not defined TRITON_CONSOLE set "TRITON_CONSOLE=series-s"
rem Current safe tuned set, aligned with launcher\Launch.cs. The old script's
rem INDIRECT_WINDOW=1, INDIRECT_BATCH=2, CARD_AWAKE=1 and AMBIENT=0.8 were legacy
rem values; the launcher's measured set uses the values below.
if not defined TRITON_AMBIENT_AIR set "TRITON_AMBIENT_AIR=1.5"
if not defined TRITON_TEXTURE_NO_WAIT set "TRITON_TEXTURE_NO_WAIT=1"
if not defined TRITON_RELAY set "TRITON_RELAY=2"
if not defined TRITON_WIDE_BACK set "TRITON_WIDE_BACK=1"
if not defined TRITON_CARD_REHASH_RUNS set "TRITON_CARD_REHASH_RUNS=1"
if not defined TRITON_JOIN_COPIES set "TRITON_JOIN_COPIES=1"
if not defined TRITON_INDIRECT_WINDOW set "TRITON_INDIRECT_WINDOW=0"
if not defined TRITON_RELAY_COPY set "TRITON_RELAY_COPY=1"
if not defined TRITON_CARD_STEPS set "TRITON_CARD_STEPS=2"
if not defined TRITON_INDIRECT_BATCH set "TRITON_INDIRECT_BATCH=1"
if not defined TRITON_MAP_THREADS set "TRITON_MAP_THREADS=1"
if not defined TRITON_CARD_AWAKE set "TRITON_CARD_AWAKE=0"
if not defined TRITON_SHOW_AFTER set "TRITON_SHOW_AFTER=1"
if not defined TRITON_AMBIENT set "TRITON_AMBIENT=0.36"
if not defined TRITON_THIN set "TRITON_THIN=1"
if not defined TRITON_JOIN_PARTS set "TRITON_JOIN_PARTS=8"
if not defined TRITON_UPLOAD_AHEAD set "TRITON_UPLOAD_AHEAD=1"
if not defined TRITON_LEVELS_ON_DEMAND set "TRITON_LEVELS_ON_DEMAND=0"
if not defined TRITON_CARD_BUFFERS_MIN_KB set "TRITON_CARD_BUFFERS_MIN_KB=64"
if not defined TRITON_XMEM_SECTION_KB set "TRITON_XMEM_SECTION_KB=20000-21000"
if not defined TRITON_PLACED_ORDER set "TRITON_PLACED_ORDER=1"
if not defined TRITON_PIPELINE_ADAPTIVE (
  if %NUMBER_OF_PROCESSORS% GEQ 16 (set "TRITON_PIPELINE_ADAPTIVE=0") else (set "TRITON_PIPELINE_ADAPTIVE=1")
)
if not defined TRITON_FRAME_INTERVAL_MS set "TRITON_FRAME_INTERVAL_MS=16.667"
if not defined TRITON_PORT_GUARD set "TRITON_PORT_GUARD=1"
if not defined TRITON_PORT_DESCRIPTORS set "TRITON_PORT_DESCRIPTORS=1"
rem Fallback defaults: CHECK=all / EVERY=1 rescans ~290 heap pages every sync (15-25 ms
rem a frame upstream) and did not stop the pop-in flicker. Use all/1 only for an A/B.
if not defined TRITON_PORT_DESCRIPTORS_CHECK set "TRITON_PORT_DESCRIPTORS_CHECK=16"
if not defined TRITON_PORT_DESCRIPTORS_EVERY set "TRITON_PORT_DESCRIPTORS_EVERY=8"
if not defined TRITON_DYNAMIC_WAIT_MS set "TRITON_DYNAMIC_WAIT_MS=30"
if not defined TRITON_PIPELINE_BOOK set "TRITON_PIPELINE_BOOK=1"
if not defined TRITON_RAW_TWIN_OFF16 set "TRITON_RAW_TWIN_OFF16=3"
if not defined TRITON_PRELUDE_WIDE set "TRITON_PRELUDE_WIDE=1"
if not defined TRITON_SEND_WIDE_KB set "TRITON_SEND_WIDE_KB=256"
if not defined TRITON_WIDE_HELP set "TRITON_WIDE_HELP=1"
if not defined TRITON_CARD_STEPS_LEAN set "TRITON_CARD_STEPS_LEAN=1"
if not defined TRITON_CARD_STEPS_BESIDE set "TRITON_CARD_STEPS_BESIDE=1"
if not defined TRITON_MERGE_ONCE set "TRITON_MERGE_ONCE=1"
if not defined TRITON_CARD_SEND_ONE_EXECUTE set "TRITON_CARD_SEND_ONE_EXECUTE=1"
if not defined TRITON_SMALL_HOST set "TRITON_SMALL_HOST=1"
if not defined TRITON_FSR4_FALLBACK set "TRITON_FSR4_FALLBACK=0"
if not defined TRITON_CARD_BUFFERS_MB set "TRITON_CARD_BUFFERS_MB=1024"
if not defined TRITON_AUTO_A set "TRITON_AUTO_A=150"
if not defined TRITON_LOG set "TRITON_LOG=warn"
"%runner%" run "%TRITON_GAME_DIR%\game_scarlett_master.exe" --execute --console %TRITON_CONSOLE% > "%~dp0triton.log" 2>&1
if errorlevel 1 (echo The game ended with an error: see triton.log & pause)
