$ErrorActionPreference = "Stop"

$Version = "1.0.0"
$StageDir = "dist/braiter-v$Version-win-x64"
$ZipPath = "dist/braiter-v$Version-win-x64.zip"

Write-Host "================================================================="
Write-Host "  Packaging Braiter v$Version Zero-External-Toolchain Release"
Write-Host "================================================================="

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }

New-Item -ItemType Directory -Force -Path "$StageDir/bin" | Out-Null
New-Item -ItemType Directory -Force -Path "$StageDir/bin/tcc" | Out-Null
New-Item -ItemType Directory -Force -Path "$StageDir/runtime" | Out-Null
New-Item -ItemType Directory -Force -Path "$StageDir/examples" | Out-Null
New-Item -ItemType Directory -Force -Path "$StageDir/benchmarks" | Out-Null
New-Item -ItemType Directory -Force -Path "$StageDir/editors/vscode" | Out-Null

# Binaries (zero Rust, zero Visual Studio, zero MSYS2 required!)
Copy-Item -Force "target/release/braiter.exe" "$StageDir/bin/braiter.exe"
Copy-Item -Force "dist/braiter_stage2.exe" "$StageDir/bin/braiter_selfhost.exe"
Copy-Item -Force "target/release/braiter_rt.dll" "$StageDir/bin/braiter_rt.dll"

# Bundled TinyCC (Route 2 fallback for --backend c99 & braiter_selfhost)
if (Test-Path "tools/tcc/tcc.exe") {
    Copy-Item -Recurse -Force "tools/tcc/*" "$StageDir/bin/tcc/"
} else {
    throw "Bundled TinyCC missing at tools/tcc/tcc.exe"
}

# Runtime headers, license & samples
Copy-Item -Force "runtime/braiter_c99_rt.h" "$StageDir/runtime/braiter_c99_rt.h"
Copy-Item -Force "runtime/braiter_http_rt.h" "$StageDir/runtime/braiter_http_rt.h"
Copy-Item -Force "runtime/braiter_win32_gui.h" "$StageDir/runtime/braiter_win32_gui.h"
Copy-Item -Force "runtime/braiter_gl_game.h" "$StageDir/runtime/braiter_gl_game.h"
Copy-Item -Force "runtime/braiter_rt.c" "$StageDir/runtime/braiter_rt.c"
Copy-Item -Force "LICENSE" "$StageDir/LICENSE"
Copy-Item -Force "examples/ffi_demo.bag" "$StageDir/examples/ffi_demo.bag"
Copy-Item -Force "benchmarks/bench_compute.bag" "$StageDir/benchmarks/bench_compute.bag"

$vsix = Get-ChildItem "editors/vscode/braiter-*.vsix" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
if ($vsix) {
    Copy-Item -Force $vsix.FullName "$StageDir/editors/vscode/$($vsix.Name)"
}

# One-click portable installer script
@'
$ErrorActionPreference = "Stop"
$InstallRoot = Join-Path $env:LOCALAPPDATA "Braiter"
Write-Host "Installing Braiter to $InstallRoot (zero Rust / VS / MSYS2 required)..."
if (Test-Path $InstallRoot) { Remove-Item -Recurse -Force $InstallRoot }
New-Item -ItemType Directory -Force -Path $InstallRoot | Out-Null
Copy-Item -Recurse -Force "$PSScriptRoot\*" $InstallRoot

$BinDir = Join-Path $InstallRoot "bin"
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not ($UserPath -split ';' | Where-Object { $_ -eq $BinDir })) {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$BinDir", "User")
    Write-Host "[OK] Added $BinDir to User PATH"
}

$vsix = Get-ChildItem (Join-Path $InstallRoot "editors\vscode\*.vsix") -ErrorAction SilentlyContinue | Select-Object -First 1
if ($vsix -and (Get-Command code -ErrorAction SilentlyContinue)) {
    code --install-extension $vsix.FullName --force
    Write-Host "[OK] Installed VS Code extension $($vsix.Name)"
}

Write-Host "[DONE] Restart your terminal and run: braiter build app.bag  or  braiter_selfhost --version"
'@ | Set-Content -Encoding UTF8 "$StageDir/install.ps1"

Compress-Archive -Path "$StageDir/*" -DestinationPath $ZipPath -Force
$sz = (Get-Item $ZipPath).Length
Write-Host ("[OK] Created portable zip: {0} ({1:N0} bytes / {2:N2} MB)" -f $ZipPath, $sz, ($sz / 1MB))

$origPath = $env:PATH
try {
    $env:PATH = ($origPath -split ';' | Where-Object { $_ -notmatch '\\\.cargo\\bin' }) -join ';'
    $ver = & "$StageDir/bin/braiter_selfhost.exe" --version
    Write-Host "[OK] Zero-Rust PATH smoke test: $ver"
} finally {
    $env:PATH = $origPath
}
