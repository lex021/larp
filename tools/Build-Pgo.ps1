param(
    [Parameter(Mandatory)]
    [ValidateSet('Instrument', 'Optimize')]
    [string] $Mode,
    [Parameter(Mandatory)]
    [string] $ProfileDirectory,
    [Parameter(Mandatory)]
    [string] $TargetDirectory
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$profileDirectory = [IO.Path]::GetFullPath($ProfileDirectory)
$targetDirectory = [IO.Path]::GetFullPath($TargetDirectory)
New-Item -ItemType Directory -Force -Path $profileDirectory | Out-Null
if ($env:RUSTFLAGS -or $env:CARGO_ENCODED_RUSTFLAGS) {
    throw 'Unset custom Rust flags before building so the profile and optimized binary use the same settings.'
}
Push-Location -LiteralPath $repo
try {
    if ($Mode -eq 'Instrument') {
        $flag = "-Cprofile-generate=$profileDirectory"
        $features = @('--features', 'pgo-generate')
    } else {
        $raw = @(Get-ChildItem -LiteralPath $profileDirectory -File -Filter '*.profraw' | Where-Object Length -gt 0)
        if (!$raw.Count) { throw 'No runtime profile. Run the instrumented build in a representative scene and quit normally first.' }
        $sysroot = & rustc --print sysroot
        if ($LASTEXITCODE -ne 0) { throw 'Could not locate the active Rust toolchain' }
        $profdata = Join-Path $sysroot "lib/rustlib/$target/bin/llvm-profdata.exe"
        if (!(Test-Path -LiteralPath $profdata -PathType Leaf)) { throw 'Run rustup component add llvm-tools-preview for the active toolchain.' }
        $merged = Join-Path $profileDirectory 'merged.profdata'
        $inputs = @($raw | ForEach-Object FullName)
        & $profdata merge -o $merged @inputs
        if ($LASTEXITCODE -ne 0) { throw 'llvm-profdata could not merge the runtime profiles' }
        $flag = "-Cprofile-use=$merged"
        $features = @()
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flag
    & cargo build --locked --release --target $target --target-dir $targetDirectory -p larp @features
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed ($LASTEXITCODE)" }
    "PGO $Mode executable: $(Join-Path $targetDirectory "$target/release/larp.exe")"
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}
