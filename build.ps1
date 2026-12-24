# Helper build script for x86_64-pc-windows-gnu on non-ASCII (Korean) paths
$cargoBin = "$env:USERPROFILE\.cargo\bin"
if (Test-Path $cargoBin) {
    $env:PATH = "$cargoBin;$env:PATH"
}
$sysroot = & rustc --print sysroot
$lld = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\bin\rust-lld.exe"
if (Test-Path $lld) {
    $env:RUSTFLAGS = "-C linker=$lld -C linker-flavor=ld.lld"
}

Write-Host "Running cargo test..."
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Building release binary..."
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exe = Get-Item "target\release\popup-blocker.exe"
Write-Host ("Built: {0} ({1:N1} KB)" -f $exe.FullName, ($exe.Length / 1KB))
