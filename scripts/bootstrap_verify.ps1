$ErrorActionPreference = "Stop"
$env:TEMP = "C:\Windows\Temp"
$env:TMP = "C:\Windows\Temp"

Write-Host "=========================================================="
Write-Host "  Braiter 1.0.0 — 3-Stage Self-Hosting Bootstrap Proof"
Write-Host "=========================================================="

# Stage 0 (Rust) -> Stage 1 (braiter_stage1.exe)
Write-Host "`n[Stage 0 -> Stage 1] Compiling selfhost/main.bag with braiter --backend c99 ..."
& braiter build selfhost/main.bag --backend c99 -o dist/braiter_stage1.exe
if ($LASTEXITCODE -ne 0) { throw "Stage 1 build failed" }
& dist/braiter_stage1.exe --version

# Stage 1 -> Stage 2 (braiter_stage2.exe)
Write-Host "`n[Stage 1 -> Stage 2] braiter_stage1.exe compiles selfhost/main.bag -> braiter_stage2.exe ..."
& dist/braiter_stage1.exe build selfhost/main.bag -o dist/braiter_stage2.exe
if ($LASTEXITCODE -ne 0) { throw "Stage 2 build failed" }
& dist/braiter_stage2.exe --version

# Stage 2 -> stage2.c, Stage 3 -> stage3.c (byte-for-byte fixed point check!)
Write-Host "`n[Fixed-Point Check] Comparing stage2.c vs stage3.c SHA256 ..."
& dist/braiter_stage1.exe emit-c selfhost/main.bag -o dist/stage2.c
if ($LASTEXITCODE -ne 0) { throw "stage2.c emit failed" }
& dist/braiter_stage2.exe emit-c selfhost/main.bag -o dist/stage3.c
if ($LASTEXITCODE -ne 0) { throw "stage3.c emit failed" }

$h2 = (Get-FileHash dist/stage2.c -Algorithm SHA256).Hash
$h3 = (Get-FileHash dist/stage3.c -Algorithm SHA256).Hash
Write-Host "  stage2.c SHA256 = $h2"
Write-Host "  stage3.c SHA256 = $h3"
if ($h2 -ne $h3) { throw "Fixed-point mismatch!" }
Write-Host "  [PASS] 100% BYTE-FOR-BYTE SELF-HOSTING FIXED POINT!"

# Binary sizes
$s1 = (Get-Item dist/braiter_stage1.exe).Length
$s2 = (Get-Item dist/braiter_stage2.exe).Length
Write-Host "`n[Binary Sizes]"
Write-Host ("  dist/braiter_stage1.exe : {0:N0} bytes ({1:N1} KB)" -f $s1, ($s1 / 1KB))
Write-Host ("  dist/braiter_stage2.exe : {0:N0} bytes ({1:N1} KB)" -f $s2, ($s2 / 1KB))

# Head-to-head benchmarks
Write-Host "`n=========================================================="
Write-Host "  Head-to-Head Benchmark: Braiter 1.0.0 vs Python vs JS"
Write-Host "=========================================================="
& dist/braiter_stage2.exe build benchmarks/bench_compute.bag -o dist/bench_compute.exe
if ($LASTEXITCODE -ne 0) { throw "bench_compute build failed" }
& dist/braiter_stage2.exe build --fast benchmarks/bench_compute.bag -o dist/bench_compute_fast.exe
if ($LASTEXITCODE -ne 0) { throw "bench_compute_fast build failed" }

Write-Host "`n--- 1a. Braiter 1.0.0 (Strict IEEE, -O3 -march=native -flto) ---"
& dist/bench_compute.exe
Write-Host "`n--- 1b. Braiter 1.0.0 (--fast, NaN-safe AVX2 vectorization) ---"
& dist/bench_compute_fast.exe
Write-Host "`n--- 2. Python ---"
if (Get-Command python -ErrorAction SilentlyContinue) { python benchmarks/bench_compute.py }
Write-Host "`n--- 3. JavaScript (Deno / V8) ---"
if (Get-Command deno -ErrorAction SilentlyContinue) { deno run benchmarks/bench_compute.js }
Write-Host "`n--- 4. JavaScript (Bun / JSC) ---"
if (Get-Command bun -ErrorAction SilentlyContinue) { bun run benchmarks/bench_compute.js }
