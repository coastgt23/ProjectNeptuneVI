# Packs a player's release of Project Neptune VI: the published launcher (dist\ProjectNeptuneVI, made by
# build.ps1), a victory.exe, release.json, the starter saves, the licence, a README.txt and the source of
# the release (source\ProjectNeptuneVI-v<version>-src.zip, git archive of HEAD: commit before packing), as
# ProjectNeptuneVI-v<version>.zip with its SHA-256 in ProjectNeptuneVI-v<version>.zip.sha256.
# It builds nothing and stops nothing: the published folder and victory.exe are only read.
#   .\package.ps1 -Version 0.9.2 -Runner E:\builds\release\victory.exe [-Out E:\releases]
param(
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string]$Runner,
  [string]$Out = '',
  [string]$Dist = ''
)
$ErrorActionPreference = 'Stop'
# (the defaults are set here: Windows PowerShell 5.1 has no $PSScriptRoot yet inside param())
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Out) { $Out = Join-Path $here 'dist' }
if (-not $Dist) { $Dist = Join-Path $here 'dist\ProjectNeptuneVI' }
if ($Version -notmatch '^\d+(\.\d+){1,3}([-+][A-Za-z0-9.]+)?$') { throw "-Version must look like 0.9.2" }
if (-not (Test-Path -LiteralPath (Join-Path $Dist 'ProjectNeptuneVI.exe'))) { throw "No published launcher in ${Dist}: run build.ps1 first." }
if (-not (Test-Path -LiteralPath $Runner -PathType Leaf) -or (Split-Path $Runner -Leaf) -ne 'victory.exe') { throw "-Runner must be a victory.exe" }
$Dist = (Resolve-Path -LiteralPath $Dist).Path.TrimEnd('\')
$repo = Split-Path $PSScriptRoot -Parent
$name = "ProjectNeptuneVI-v$Version"
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path -LiteralPath $Out).Path
$stage = Join-Path $Out "$name-staging"
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory $stage | Out-Null

# the published launcher, without what a player's copy must not carry: this PC's pointers, debug symbols,
# NVIDIA's and AMD's DLLs (players fetch or bring their own), leftover *.old copies
$left = New-Object System.Collections.Generic.List[string]
Get-ChildItem -LiteralPath $Dist -Recurse -File | ForEach-Object {
  $rel = $_.FullName.Substring($Dist.Length + 1)
  $leaf = $_.Name
  if ($leaf -in @('neptune-build.txt', 'neptune-cache.txt', 'release.json', 'commit.txt', 'victory.exe') -or
      $leaf -like '*.pdb' -or $leaf -like '*.old' -or $leaf -like 'sl.*.dll' -or $leaf -like 'nvngx*.dll' -or
      $leaf -like 'amd_fidelityfx*.dll' -or $leaf -like 'amd_*.dll' -or
      $leaf -like 'Microsoft.Web.WebView2.*.xml') { $left.Add($rel); return }
  $to = Join-Path $stage $rel
  New-Item -ItemType Directory -Force (Split-Path $to -Parent) | Out-Null
  Copy-Item -LiteralPath $_.FullName -Destination $to
}
Copy-Item -LiteralPath $Runner -Destination (Join-Path $stage 'victory.exe')

# the starter saves (normally in the published folder already), the mods folder's README, the licence
$saves = Join-Path $stage 'saves'
if (-not (Test-Path -LiteralPath $saves)) {
  New-Item -ItemType Directory $saves | Out-Null
  Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot 'saves') -Filter *.zip -File | Copy-Item -Destination $saves
}
$mods = Join-Path $repo 'mods\README.md'
if (Test-Path -LiteralPath $mods) {
  New-Item -ItemType Directory -Force (Join-Path $stage 'mods') | Out-Null
  Copy-Item -LiteralPath $mods -Destination (Join-Path $stage 'mods\README.md')
}
Copy-Item -LiteralPath (Join-Path $repo 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')

# the source of this release, inside the release (GPL: the source goes with the program, so the README
# needs to name no website): the committed files of HEAD, no history, so no author names or addresses
$srcDir = Join-Path $stage 'source'
New-Item -ItemType Directory -Force $srcDir | Out-Null
$srcZip = Join-Path $srcDir "$name-src.zip"
& git -C $repo archive --format=zip "--prefix=$name-src/" -o $srcZip HEAD
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $srcZip)) { throw "The source could not be exported (git archive HEAD in $repo): a release is not packed without its source." }
if ((& git -C $repo status --porcelain --untracked-files=no) -ne $null) { Write-Host "Note: uncommitted changes are not in the source zip (it holds HEAD)." -ForegroundColor Yellow }

# release.json: what the launcher reads beside victory.exe (version; date and commit are shown)
$release = [ordered]@{ version = $Version; date = (Get-Date -Format 'yyyy-MM-dd') }
try { $commit = (& git -C $repo rev-parse --short=9 HEAD 2>$null); if ($LASTEXITCODE -eq 0 -and $commit) { $release.commit = "$commit".Trim() } } catch { }
[System.IO.File]::WriteAllText((Join-Path $stage 'release.json'), ($release | ConvertTo-Json -Compress), (New-Object System.Text.UTF8Encoding $false))

$readme = @"
Project Neptune VI $Version

Runs an Xbox Series title on Windows from your own dump. No game files are included.

1. Unpack this zip anywhere you can write to (not Program Files), for example C:\Games\ProjectNeptuneVI.
2. Run ProjectNeptuneVI.exe and pick your dump's game_scarlett_master.exe.
3. Press Play once and wait until you are in the game. This first start is slow and the picture is
   incomplete for a while: the game is listing its shaders. Then close the game.
4. Press Warm shaders once (20 to 60 minutes, depending on the PC). From then on Play starts normally.
   The launcher tells you if shaders ever need preparing again (after a new graphics driver, or a
   new release that changes how shaders are translated).

Your settings, saves and shader cache live in %LOCALAPPDATA%.

Source code: source\$name-src.zip in this folder (the exact source of this release).
Licence: GPL-3.0-or-later (LICENSE.txt). NVIDIA's DLSS files and AMD's upscaler DLL are not included.
"@
[System.IO.File]::WriteAllText((Join-Path $stage 'README.txt'), ($readme -replace "`r?`n", "`r`n"), (New-Object System.Text.UTF8Encoding $false))

# the zip (entries at its top level, forward slashes) and its SHA-256
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = Join-Path $Out "$name.zip"
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
# entry by entry: Windows PowerShell's ZipFile.CreateFromDirectory writes backslashes into the names
$fs = [System.IO.File]::Open($zip, [System.IO.FileMode]::CreateNew)
$za = New-Object System.IO.Compression.ZipArchive($fs, [System.IO.Compression.ZipArchiveMode]::Create)
try {
  Get-ChildItem -LiteralPath $stage -Recurse -File | ForEach-Object {
    $entry = $_.FullName.Substring($stage.Length + 1).Replace('\', '/')
    [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($za, $_.FullName, $entry, [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
  }
} finally { $za.Dispose(); $fs.Dispose() }
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[System.IO.File]::WriteAllText("$zip.sha256", "$hash  $name.zip`n", (New-Object System.Text.UTF8Encoding $false))
Remove-Item -LiteralPath $stage -Recurse -Force

Write-Host "Packed $zip ($((Get-Item -LiteralPath $zip).Length) bytes)" -ForegroundColor Green
Write-Host "SHA-256 $hash"
if ($left.Count -gt 0) { Write-Host ("Left out: " + ($left -join ', ')) }
