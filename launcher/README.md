# Project Neptune VI launcher

The player's launcher for Project Neptune VI, for Windows and Linux: set-up, Play, shader warm-up
and saves. It ships in each release, beside `victory.exe`.

## Building

Needs the .NET 8 SDK.

**Windows** (PowerShell, from this folder):

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1          # -> dist\ProjectNeptuneVI
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Linux   # -> dist\ProjectNeptuneVI-linux-x64.tar.gz
```

**Linux:**

```bash
./build.sh --release   # Native AOT: one native executable
```

The Linux app needs GTK 3 and WebKitGTK 4.1 (desktop distros have them). It runs `victory.exe`
through Wine or Proton: Settings › General › Runner.

The app is one executable plus its `ui` folder; keep them together.
## Releases

`package.ps1 -Version 0.9.2 -Runner <path of victory.exe> [-Out <folder>]` packs a
player's release from the published launcher (`dist\ProjectNeptuneVI`, made by `build.ps1`; it builds
nothing and stops nothing): the launcher and its `ui` folder, `victory.exe`, `release.json`, the starter
saves, `mods\README.md`, `LICENSE.txt` and a short `README.txt`, without `neptune-build.txt`,
`neptune-cache.txt`, `*.pdb` or any NVIDIA or AMD DLL. It writes `ProjectNeptuneVI-v0.9.2.zip`, entries at
its top level, and `ProjectNeptuneVI-v0.9.2.zip.sha256`. `release.json` is:

```json
{ "version": "0.9.2", "date": "2026-11-27", "commit": "d27108504" }
```

- `version` is shown in the app.
- Without `release.json` (or without `version`) the app shows "dev build".

## What the app keeps, and where

- Settings and run history: `%LOCALAPPDATA%\ProjectNeptune`, or `~/.local/share/ProjectNeptune` on Linux.
- Saves kept with the save manager: the VI Save Manager folder.
- Nothing is uploaded. The app asks the internet only for NVIDIA's DLSS files, on the player's click.

## Layout

| Path | What |
|---|---|
| `Program.cs` | Start-up, one window at a time; the save manager (from VI Save Manager) |
| `App.cs` | Messages between the page and the app |
| `Launch.cs` | Settings, `release.json`, running `victory.exe` with the tuned switch set, warm-up, the PC checks |
| `package.ps1` | Packs a player's release zip from the published launcher and a `victory.exe` |
| `SaveLocations.cs` | Where the game keeps its saves |
| `WindowsHost.cs`, `LinuxHost.cs` | The window: WebView2 on Windows, GTK + WebKitGTK on Linux, our own title bar |
| `ui/` | The page: `index.html`, `home.js`, `home.css`, `frame.js` (title bar), fonts, icons |
| `branding/` | Logos and icons (SVG and PNG) |
