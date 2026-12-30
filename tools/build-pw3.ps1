param(
    [ValidateSet("all", "launcher", "reader", "send")]
    [string]$Crate = "all",
    [string]$TargetRoot = "",
    [switch]$Offline
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
if (-not $TargetRoot) { $TargetRoot = Join-Path $root "target" }
$sysroot = (& rustc --print sysroot).Trim()
$hostLine = (& rustc -vV | Select-String -Pattern '^host: ').Line
if (-not $hostLine) { throw "could not determine rustc host triple" }
$hostTriple = $hostLine.Substring(5).Trim()
$lld = Join-Path $sysroot "lib\rustlib\$hostTriple\bin\rust-lld.exe"
if (-not (Test-Path -LiteralPath $lld)) {
    $lld = Get-ChildItem -Path $sysroot -Recurse -File -Filter "rust-lld*" -ErrorAction Stop |
        Select-Object -First 1 -ExpandProperty FullName
}
if (-not $lld) { throw "rust-lld not found under $sysroot" }

$musl = (Join-Path $root "rust\musl-stubs") -replace '\\', '/'
$env:CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER = $lld
$env:RUST_FONTCONFIG_DLOPEN = "1"
$env:RUSTFLAGS = "-L native=$musl"

$crates = @()
if ($Crate -in @("all", "launcher")) { $crates += @{ Name = "kindle-launcher"; Dir = "pw3-launcher" } }
if ($Crate -in @("all", "reader")) { $crates += @{ Name = "kindle-reader"; Dir = "pw3-reader" } }
if ($Crate -in @("all", "send")) { $crates += @{ Name = "kindle-send"; Dir = "pw3-send" } }

foreach ($item in $crates) {
    Write-Host "==> building pw3/$($item.Name)"
    $env:CARGO_TARGET_DIR = Join-Path $TargetRoot $item.Dir
    Push-Location (Join-Path $root "pw3\rust\$($item.Name)")
    try {
        $cargoArgs = @("build", "--release", "--target", "armv7-unknown-linux-musleabihf")
        if ($Offline) { $cargoArgs += "--offline" }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally {
        Pop-Location
    }
}
