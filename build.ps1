param([string]$TargetDir = "")

$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (-not (Test-Path (Join-Path $cargoBin "cargo.exe"))) {
    $cargoCommand = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if ($cargoCommand) { $cargoBin = Split-Path $cargoCommand.Source -Parent }
}
$cargo = Join-Path $cargoBin "cargo.exe"
$rustc = Join-Path $cargoBin "rustc.exe"
if (-not (Test-Path $cargo)) { throw "cargo not found: $cargo" }

$sysroot = (& $rustc --print sysroot).Trim()
$sysrootBin = Join-Path $sysroot "bin"
$selfContained = Join-Path $sysroot "lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$tools = if ($env:MTS_RUST_TOOLS) { $env:MTS_RUST_TOOLS } else { Join-Path $env:USERPROFILE ".rust-tools" }
$binutils = Join-Path $tools "msys2-binutils\mingw64\bin"
$gitUcrt = "D:\Software\Git\ucrt64\bin"
if (-not (Test-Path $gitUcrt)) {
    $gitCommand = Get-Command git.exe -ErrorAction SilentlyContinue
    if ($gitCommand) {
        $gitRoot = Split-Path (Split-Path $gitCommand.Source -Parent) -Parent
        $candidate = Join-Path $gitRoot "ucrt64\bin"
        if (Test-Path $candidate) { $gitUcrt = $candidate }
    }
}

$realDlltool = Join-Path $selfContained "dlltool.exe"
$realAs = Join-Path $binutils "as.exe"
if (-not (Test-Path $realDlltool)) { throw "Rust GNU dlltool not found: $realDlltool" }
if (-not (Test-Path $realAs)) { throw "MinGW as.exe not found: $realAs" }

$wrapperDir = Join-Path $tools "dlltool-wrapper"
$wrapper = Join-Path $wrapperDir "dlltool-wrapper.exe"
if (-not (Test-Path $wrapper)) {
    New-Item -ItemType Directory -Path $wrapperDir -Force | Out-Null
    & $rustc -O (Join-Path $root "tools\dlltool_wrapper.rs") -o $wrapper
    if ($LASTEXITCODE -ne 0) { throw "failed to build dlltool wrapper" }
}

if (-not $TargetDir) {
    if ($env:MTS_RUST_TARGET_DIR) {
        $TargetDir = $env:MTS_RUST_TARGET_DIR
    } else {
        # Keep output paths short: GNU dlltool on Windows cannot create
        # import-library temp files under a very deep target directory.
        $TargetDir = Join-Path ([System.IO.Path]::GetPathRoot($root)) "mts-rust-target"
    }
}

$env:MTS_REAL_DLLTOOL = $realDlltool
$env:MTS_REAL_AS = $realAs
$env:CARGO_TARGET_DIR = $TargetDir
$env:Path = @($cargoBin, $sysrootBin, $selfContained, $binutils, $gitUcrt, $env:Path) -join ";"

$windres = Join-Path $binutils "windres.exe"
if (-not (Test-Path $windres)) { throw "windres.exe not found: $windres" }
New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
$resourceObject = Join-Path $TargetDir "app.res.o"
& $windres -O coff -i (Join-Path $root "app.rc") -o $resourceObject
if ($LASTEXITCODE -ne 0) { throw "windres failed" }

$env:RUSTFLAGS = "-C dlltool=$wrapper -C link-self-contained=yes -C link-arg=$resourceObject"

$exe = Join-Path $TargetDir "release\minithemeswitch-rs.exe"
Push-Location $root
try {
    # A custom link-arg makes rustc drop its implicit self-contained mode, so
    # request it explicitly to keep the MinGW CRT search paths.
    # cargo doesn't know app.rc changed (it is linked via RUSTFLAGS), so
    # discard this package's cached link outputs after every windres run.
    & $cargo clean -p minithemeswitch-rs --release
    & $cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $dist = Join-Path $root "dist"
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $out = Join-Path $dist "MiniThemeSwitch-v2.0.3.exe"
    Copy-Item -LiteralPath $exe -Destination $out -Force
    Write-Host "Built: $out"
} finally {
    Pop-Location
}
