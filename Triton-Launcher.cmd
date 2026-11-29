@echo off
rem Opens the player's launcher. The first time (or when a build is missing) it installs what building
rem needs and builds the game and the launcher: launcher\setup.ps1.
rem (Triton) A triton.exe built outside this tree (CARGO_TARGET_DIR): put its folder, or its own path,
rem on the first line of triton-build.txt beside this file; that build is then used and none is made here.
setlocal
set "app=%~dp0launcher\dist\ProjectTritonVI\ProjectTritonVI.exe"
set "build=%~dp0target\release\triton.exe"
set "pinned="
if exist "%~dp0triton-build.txt" for /f "usebackq delims=" %%L in ("%~dp0triton-build.txt") do if not defined pinned set "pinned=%%~L"
if defined pinned if exist "%pinned%\triton.exe" set "build=%pinned%\triton.exe"
if defined pinned if not exist "%pinned%\triton.exe" set "build=%pinned%"
if not exist "%app%" goto setup
if not exist "%build%" goto setup
goto open
:setup
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0launcher\setup.ps1"
if errorlevel 1 (
  echo.
  echo Set-up stopped; see above.
  pause
  exit /b 1
)
:open
start "" "%app%"
