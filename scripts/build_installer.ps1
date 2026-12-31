$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$StageBin = Join-Path $RepoRoot "dist\braiter-v1.0.0-win-x64\bin\braiter.exe"
$IssPath = Join-Path $PSScriptRoot "braiter_setup.iss"
$OutExe = Join-Path $RepoRoot "dist\BraiterSetup-1.0.0-win-x64.exe"

if (-not (Test-Path $StageBin)) {
    throw "Staging directory missing ($StageBin). Run scripts\package_release.ps1 first."
}

$isccCandidates = @(
    (Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe",
    (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
)
$iscc = $isccCandidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
    throw "Inno Setup 6 (ISCC.exe) not found. Install via: winget install JRSoftware.InnoSetup"
}

Write-Host "Building Braiter Setup Installer with $iscc ..."
& $iscc $IssPath
if ($LASTEXITCODE -ne 0) {
    throw "ISCC failed with exit code $LASTEXITCODE"
}

$size = (Get-Item $OutExe).Length
$hash = (Get-FileHash $OutExe -Algorithm SHA256).Hash.ToUpperInvariant()
Write-Host ("[OK] Built installer: {0} ({1:N0} bytes / {2:N2} MB)" -f $OutExe, $size, ($size / 1MB))
Write-Host ("SHA256={0}" -f $hash)
