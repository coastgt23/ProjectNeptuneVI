@echo off
rem Starts Neptune with the current safe tuned set. The cache is kept OUTSIDE this
rem repository (config rejects a repo-local cache); set VICTORY_GAME_DIR and, on a
rem non-RTX card, VICTORY_FSR_DLL in neptune.local.cmd beside this file. Logs stay here.
setlocal EnableExtensions DisableDelayedExpansion
for /f "tokens=1 delims==" %%v in ('set VICTORY_ 2^>nul') do set "%%v="
if exist "%~dp0neptune.local.cmd" call "%~dp0neptune.local.cmd"
if not defined VICTORY_GAME_DIR set "VICTORY_GAME_DIR=%~dp0..\GTA6.Xbox.v1.0.2.1"
if not exist "%VICTORY_GAME_DIR%\game_scarlett_master.exe" (
  echo Set VICTORY_GAME_DIR in neptune.local.cmd to your own dump folder with game_scarlett_master.exe.
  pause & exit /b 2
)
set "runner=%~dp0target\release\victory.exe"
if not exist "%runner%" (
  echo Build the game first: cargo build --release -p victory
  pause & exit /b 2
)
if not defined VICTORY_CACHE_DIR set "VICTORY_CACHE_DIR=%LOCALAPPDATA%\Neptune\cache"
if not defined VICTORY_REPLACE_STREAMS if exist "%~dp0mods\input_icons_kbm.gfx" set "VICTORY_REPLACE_STREAMS=data.rpf@293433344=%~dp0mods\input_icons_kbm.gfx"
if not defined VICTORY_STREAMLINE_DIR set "VICTORY_STREAMLINE_DIR=%~dp0target\release\streamline"
rem Series S by default: the dump and the low-VRAM path. DLSS/frame generation are NOT
rem enabled here; set VICTORY_DLSS and VICTORY_FRAMEGEN in neptune.local.cmd only on an
rem RTX card. On other cards set VICTORY_FSR_DLL to a PC amd_fidelityfx_upscaler_dx12.dll
rem that you supply outside the repository.
if not defined VICTORY_CONSOLE set "VICTORY_CONSOLE=series-s"
rem Current safe tuned set, aligned with launcher\Launch.cs. The old script's
rem INDIRECT_WINDOW=1, INDIRECT_BATCH=2, CARD_AWAKE=1 and AMBIENT=0.8 were legacy
rem values; the launcher's measured set uses the values below.
if not defined VICTORY_AMBIENT_AIR set "VICTORY_AMBIENT_AIR=1.5"
if not defined VICTORY_TEXTURE_NO_WAIT set "VICTORY_TEXTURE_NO_WAIT=1"
if not defined VICTORY_RELAY set "VICTORY_RELAY=2"
if not defined VICTORY_WIDE_BACK set "VICTORY_WIDE_BACK=1"
if not defined VICTORY_CARD_REHASH_RUNS set "VICTORY_CARD_REHASH_RUNS=1"
if not defined VICTORY_JOIN_COPIES set "VICTORY_JOIN_COPIES=1"
if not defined VICTORY_INDIRECT_WINDOW set "VICTORY_INDIRECT_WINDOW=0"
if not defined VICTORY_RELAY_COPY set "VICTORY_RELAY_COPY=1"
if not defined VICTORY_CARD_STEPS set "VICTORY_CARD_STEPS=2"
if not defined VICTORY_INDIRECT_BATCH set "VICTORY_INDIRECT_BATCH=1"
if not defined VICTORY_MAP_THREADS set "VICTORY_MAP_THREADS=1"
if not defined VICTORY_CARD_AWAKE set "VICTORY_CARD_AWAKE=0"
if not defined VICTORY_SHOW_AFTER set "VICTORY_SHOW_AFTER=1"
if not defined VICTORY_AMBIENT set "VICTORY_AMBIENT=0.36"
if not defined VICTORY_THIN set "VICTORY_THIN=1"
if not defined VICTORY_JOIN_PARTS set "VICTORY_JOIN_PARTS=8"
if not defined VICTORY_UPLOAD_AHEAD set "VICTORY_UPLOAD_AHEAD=1"
if not defined VICTORY_LEVELS_ON_DEMAND set "VICTORY_LEVELS_ON_DEMAND=0"
if not defined VICTORY_CARD_BUFFERS_MIN_KB set "VICTORY_CARD_BUFFERS_MIN_KB=64"
if not defined VICTORY_XMEM_SECTION_KB set "VICTORY_XMEM_SECTION_KB=20000-21000"
if not defined VICTORY_PLACED_ORDER set "VICTORY_PLACED_ORDER=1"
if not defined VICTORY_PIPELINE_ADAPTIVE (
  if %NUMBER_OF_PROCESSORS% GEQ 16 (set "VICTORY_PIPELINE_ADAPTIVE=0") else (set "VICTORY_PIPELINE_ADAPTIVE=1")
)
if not defined VICTORY_FRAME_INTERVAL_MS set "VICTORY_FRAME_INTERVAL_MS=16.667"
if not defined VICTORY_PORT_GUARD set "VICTORY_PORT_GUARD=1"
if not defined VICTORY_PORT_DESCRIPTORS set "VICTORY_PORT_DESCRIPTORS=1"
rem Fallback defaults: CHECK=all / EVERY=1 rescans ~290 heap pages every sync (15-25 ms
rem a frame upstream) and did not stop the pop-in flicker. Use all/1 only for an A/B.
if not defined VICTORY_PORT_DESCRIPTORS_CHECK set "VICTORY_PORT_DESCRIPTORS_CHECK=16"
if not defined VICTORY_PORT_DESCRIPTORS_EVERY set "VICTORY_PORT_DESCRIPTORS_EVERY=8"
if not defined VICTORY_DYNAMIC_WAIT_MS set "VICTORY_DYNAMIC_WAIT_MS=30"
if not defined VICTORY_PIPELINE_BOOK set "VICTORY_PIPELINE_BOOK=1"
if not defined VICTORY_RAW_TWIN_OFF16 set "VICTORY_RAW_TWIN_OFF16=3"
if not defined VICTORY_PRELUDE_WIDE set "VICTORY_PRELUDE_WIDE=1"
if not defined VICTORY_SEND_WIDE_KB set "VICTORY_SEND_WIDE_KB=256"
if not defined VICTORY_WIDE_HELP set "VICTORY_WIDE_HELP=1"
if not defined VICTORY_CARD_STEPS_LEAN set "VICTORY_CARD_STEPS_LEAN=1"
if not defined VICTORY_CARD_STEPS_BESIDE set "VICTORY_CARD_STEPS_BESIDE=1"
if not defined VICTORY_MERGE_ONCE set "VICTORY_MERGE_ONCE=1"
if not defined VICTORY_CARD_SEND_ONE_EXECUTE set "VICTORY_CARD_SEND_ONE_EXECUTE=1"
if not defined VICTORY_SMALL_HOST set "VICTORY_SMALL_HOST=1"
if not defined VICTORY_FSR4_FALLBACK set "VICTORY_FSR4_FALLBACK=0"
if not defined VICTORY_CARD_BUFFERS_MB set "VICTORY_CARD_BUFFERS_MB=1024"
if not defined VICTORY_AUTO_A set "VICTORY_AUTO_A=150"
if not defined VICTORY_LOG set "VICTORY_LOG=warn"
"%runner%" run "%VICTORY_GAME_DIR%\game_scarlett_master.exe" --execute --console %VICTORY_CONSOLE% > "%~dp0neptune.log" 2>&1
if errorlevel 1 (echo The game ended with an error: see neptune.log & pause)
