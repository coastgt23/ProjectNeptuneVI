# Builds Project Neptune VI, the player's launcher (it ships in each release, beside victory.exe).
#   .\build.ps1          Windows -> dist\ProjectNeptuneVI\ProjectNeptuneVI.exe (keep the ui folder beside it)
#   .\build.ps1 -Linux   Linux   -> dist\ProjectNeptuneVI-linux-x64.tar.gz (one self-contained program;
#                        the Linux PC needs GTK 3 and WebKitGTK 4.1, which desktop distros have)
# Run with: powershell -ExecutionPolicy Bypass -File .\build.ps1
param([switch]$Linux)
$ErrorActionPreference = 'Stop'
$name = 'ProjectNeptuneVI'
$proj = Join-Path $PSScriptRoot 'Neptune.csproj'
if ($Linux) {
  $out = Join-Path $PSScriptRoot "dist\$name-linux-x64"
  if (Test-Path $out) { Remove-Item $out -Recurse -Force }
  dotnet publish $proj -c Release -r linux-x64 -p:PublishAot=false -p:SelfContained=true -p:PublishSingleFile=true `
    -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true -o $out
  if ($LASTEXITCODE -ne 0) { throw "Build failed." }
  $tar = Join-Path $PSScriptRoot "dist\$name-linux-x64.tar.gz"
  if (Test-Path $tar) { Remove-Item $tar -Force }
  tar -czf $tar -C $out .
  Write-Host ""
  Write-Host "Built $tar" -ForegroundColor Green
  Write-Host "On Linux: tar -xzf $name-linux-x64.tar.gz && chmod +x $name && ./$name"
  exit 0
}
# a running copy locks its exe
Get-Process $name -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300
$out = Join-Path $PSScriptRoot "dist\$name"
dotnet publish $proj -c Release -r win-x64 -o $out
if ($LASTEXITCODE -ne 0) { throw "Build failed." }
Write-Host ""
Write-Host "Built $out\$name.exe" -ForegroundColor Green
