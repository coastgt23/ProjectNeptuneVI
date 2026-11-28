@echo off
rem Starts Neptune with the tuned settings: Series X at a 1440p output, DLSS, frame generation, the
rem "Preparing shaders" screen first. Everything stays in this folder: the cache in cache\, the
rem keyboard prompt icons in mods\ (built from your own data.rpf: tools\gfx_input_icons.py), the log in
rem neptune.log. Your game folder: VICTORY_GAME_DIR in neptune.local.cmd beside this file.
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
if not defined VICTORY_CACHE_DIR set "VICTORY_CACHE_DIR=%~dp0cache"
if not defined VICTORY_REPLACE_STREAMS if exist "%~dp0mods\input_icons_kbm.gfx" set "VICTORY_REPLACE_STREAMS=data.rpf@293433344=%~dp0mods\input_icons_kbm.gfx"
if not defined VICTORY_STREAMLINE_DIR set "VICTORY_STREAMLINE_DIR=%~dp0target\release\streamline"
rem Picture: Series X, 1440p output, DLSS (dlaa, quality, balanced, performance), frame generation 2x
rem (F1 in the game switches frame generation live).
if not defined VICTORY_CONSOLE set "VICTORY_CONSOLE=series-x"
if not defined VICTORY_NATIVE_1440P set "VICTORY_NATIVE_1440P=1"
if not defined VICTORY_DLSS set "VICTORY_DLSS=1"
if not defined VICTORY_DLSS_MODE set "VICTORY_DLSS_MODE=performance"
if not defined VICTORY_FRAMEGEN set "VICTORY_FRAMEGEN=1"
if not defined VICTORY_FRAMEGEN_X set "VICTORY_FRAMEGEN_X=2"
rem The tuned switch set.
if not defined VICTORY_AMBIENT_AIR set "VICTORY_AMBIENT_AIR=1.5"
if not defined VICTORY_TEXTURE_NO_WAIT set "VICTORY_TEXTURE_NO_WAIT=1"
if not defined VICTORY_RELAY set "VICTORY_RELAY=2"
if not defined VICTORY_WIDE_BACK set "VICTORY_WIDE_BACK=1"
if not defined VICTORY_CARD_REHASH_RUNS set "VICTORY_CARD_REHASH_RUNS=1"
if not defined VICTORY_JOIN_COPIES set "VICTORY_JOIN_COPIES=1"
if not defined VICTORY_INDIRECT_WINDOW set "VICTORY_INDIRECT_WINDOW=1"
if not defined VICTORY_RELAY_COPY set "VICTORY_RELAY_COPY=1"
if not defined VICTORY_CARD_STEPS set "VICTORY_CARD_STEPS=2"
if not defined VICTORY_INDIRECT_BATCH set "VICTORY_INDIRECT_BATCH=2"
if not defined VICTORY_MAP_THREADS set "VICTORY_MAP_THREADS=1"
if not defined VICTORY_CARD_AWAKE set "VICTORY_CARD_AWAKE=1"
if not defined VICTORY_SHOW_AFTER set "VICTORY_SHOW_AFTER=1"
if not defined VICTORY_AMBIENT set "VICTORY_AMBIENT=0.8"
if not defined VICTORY_THIN set "VICTORY_THIN=1"
if not defined VICTORY_JOIN_PARTS set "VICTORY_JOIN_PARTS=8"
if not defined VICTORY_UPLOAD_AHEAD set "VICTORY_UPLOAD_AHEAD=1"
if not defined VICTORY_LEVELS_ON_DEMAND set "VICTORY_LEVELS_ON_DEMAND=0"
if not defined VICTORY_CARD_BUFFERS_MIN_KB set "VICTORY_CARD_BUFFERS_MIN_KB=64"
if not defined VICTORY_XMEM_SECTION_KB set "VICTORY_XMEM_SECTION_KB=20000-21000"
if not defined VICTORY_PLACED_ORDER set "VICTORY_PLACED_ORDER=1"
if not defined VICTORY_PIPELINE_ADAPTIVE set "VICTORY_PIPELINE_ADAPTIVE=1"
if not defined VICTORY_SMALL_HOST set "VICTORY_SMALL_HOST=1"
if not defined VICTORY_AUTO_A set "VICTORY_AUTO_A=150"
if not defined VICTORY_LOG set "VICTORY_LOG=info"
"%runner%" run "%VICTORY_GAME_DIR%\game_scarlett_master.exe" --console %VICTORY_CONSOLE% --execute > "%~dp0neptune.log" 2>&1
if errorlevel 1 (echo The game ended with an error: see neptune.log & pause)
