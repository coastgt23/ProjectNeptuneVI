# First-run set-up for Neptune: installs what building needs (winget asks before each install), then
# builds the game (target\release\victory.exe) and the launcher. Run by Neptune-Launcher.cmd; safe to run again.
#   -Check   only say what is missing, install and build nothing
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

# Translated shaders and pipelines are cached on disk. A drive that is nearly full turns
# the first run and every warm-up into a stall (or a failure). Say so before the long
# build, and name the file that moves the cache; the file itself holds this PC's paths.
function Test-CacheDrive {
  $pin = Join-Path $root 'neptune-cache.txt'
  $dir = Join-Path $env:LOCALAPPDATA 'Neptune\cache'
  if (Test-Path $pin) {
    $line = Get-Content $pin | Where-Object { $_.Trim() } | Select-Object -First 1
    if ($line) { $dir = $line.Trim().Trim('"') }
  }
  try { $drive = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($dir)) } catch { return }
  $name = $drive.TrimEnd('\', ':')
  $free = (Get-PSDrive -Name $name -ErrorAction SilentlyContinue).Free
  if ($null -ne $free -and $free -lt 10GB) {
    Write-Host "`nNote: the shader cache drive $name has $([math]::Round($free / 1GB, 1)) GB free." -ForegroundColor Yellow
    Write-Host '      A warm-up needs several GB. Put another folder on the first line of' -ForegroundColor Yellow
    Write-Host "      $pin to keep the cache off this drive.`n" -ForegroundColor Yellow
  }
}

# An install puts its folder on the machine's PATH, not this window's: read it again.
function Update-Path {
  $env:PATH = [Environment]::GetEnvironmentVariable('PATH', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('PATH', 'User') +
              ";$env:USERPROFILE\.cargo\bin"
}
function Test-Tool([string]$name) { [bool](Get-Command $name -ErrorAction SilentlyContinue) }
function Test-Msvc {
  $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
  if (-not (Test-Path $vswhere)) { return $false }
  [bool](& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
}
function Install([string]$what, [string]$id, [string[]]$more = @()) {
  if (-not (Test-Tool winget)) {
    throw "$what is missing and winget is not on this PC. Install it by hand, then run Neptune-Launcher.cmd again."
  }
  Write-Host "`nInstalling $what (winget $id)..." -ForegroundColor Cyan
  winget install --id $id --exact --source winget @more
  if ($LASTEXITCODE -ne 0) { throw "Installing $what failed (winget exit code $LASTEXITCODE)." }
  Update-Path
}

Update-Path
Test-CacheDrive
$game = Join-Path $root 'target\release\victory.exe'
# (Neptune) neptune-build.txt beside Neptune-Launcher.cmd: its first line is the folder of a victory.exe
# built elsewhere (or that exe). Then that build is used, and no game is built or installed for here.
$pinFile = Join-Path $root 'neptune-build.txt'
if (Test-Path $pinFile) {
  $line = Get-Content $pinFile | Where-Object { $_.Trim() } | Select-Object -First 1
  if ($line) {
    $p = $line.Trim().Trim('"')
    $game = if ($p -like '*.exe') { $p } else { Join-Path $p 'victory.exe' }
    if (-not $Check -and -not (Test-Path $game)) {
      throw "neptune-build.txt points at $game, which is not there. Build it, or fix or delete neptune-build.txt."
    }
  }
}
$app = Join-Path $root 'launcher\dist\ProjectNeptuneVI\ProjectNeptuneVI.exe'
$needs = [ordered]@{
  '.NET 8 SDK (builds the launcher)'           = -not (Test-Path $app) -and -not (Test-Tool dotnet)
  'Rust (builds the game)'                     = -not (Test-Path $game) -and -not (Test-Tool cargo)
  'Visual Studio C++ build tools (for Rust)'   = -not (Test-Path $game) -and -not (Test-Msvc)
}
if ($Check) { $needs.GetEnumerator() | ForEach-Object { '{0}: {1}' -f $_.Key, $(if ($_.Value) { 'missing' } else { 'ok' }) }; exit 0 }

if ($needs['Visual Studio C++ build tools (for Rust)']) {
  # The C++ workload with a Windows SDK: what Rust's MSVC toolchain links with (a few GB; asks for admin rights)
  Install 'the Visual Studio C++ build tools' 'Microsoft.VisualStudio.2022.BuildTools' @('--override',
    '--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended')
}
if ($needs['Rust (builds the game)']) { Install 'Rust' 'Rustlang.Rustup' }
if ($needs['.NET 8 SDK (builds the launcher)']) { Install 'the .NET 8 SDK' 'Microsoft.DotNet.SDK.8' }

if (-not (Test-Path $game)) {
  Write-Host "`nBuilding the game (the first time takes several minutes)..." -ForegroundColor Cyan
  Push-Location $root
  try { cargo build --release --locked -p victory; if ($LASTEXITCODE -ne 0) { throw 'Building the game failed.' } } finally { Pop-Location }
}
if (-not (Test-Path $app)) {
  Write-Host "`nBuilding the launcher..." -ForegroundColor Cyan
  & (Join-Path $PSScriptRoot 'build.ps1')
}
Write-Host "`nReady." -ForegroundColor Green
