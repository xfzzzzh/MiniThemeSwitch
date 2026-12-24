param([string]$TargetDir = "")

$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
$cargo = Join-Path $cargoBin "cargo.exe"
$rustc = Join-Path $cargoBin "rustc.exe"
if (-not (Test-Path $cargo)) { throw "cargo not found: $cargo" }

$sysroot = (& $rustc --print sysroot).Trim()
$sysrootBin = Join-Path $sysroot "bin"
$selfContained = Join-Path $sysroot "lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
$tools = Join-Path $env:USERPROFILE ".rust-tools"
$binutils = Join-Path $tools "msys2-binutils\mingw64\bin"
$gitUcrt = "D:\Software\Git\ucrt64\bin"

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

$env:RUSTFLAGS = "-C dlltool=$wrapper"

Push-Location $root
try {
    # link-arg is applied to the final binary only (not build scripts).
    # Passing a custom link arg makes rustc drop its implicit self-contained
    # mode, so request it explicitly to keep the MinGW CRT search paths.
    & $cargo rustc --release -- "-C" "link-arg=$resourceObject" "-C" "link-self-contained=yes"
    if ($LASTEXITCODE -ne 0) { throw "cargo rustc failed" }

    $exe = Join-Path $TargetDir "release\minithemeswitch-rs.exe"
    $dist = Join-Path (Split-Path $root -Parent) "dist"
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $out = Join-Path $dist "MiniThemeSwitch-v1.0.2-rust.exe"
    Copy-Item -LiteralPath $exe -Destination $out -Force
    Write-Host "Built: $out"
} finally {
    Pop-Location
}
