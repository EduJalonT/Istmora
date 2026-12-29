# Compila Istmora y deja el ejecutable en dist\. Uso: .\compilar.ps1 [-Test] [-Features sim] [-Out carpeta]
param([switch]$Test, [string]$Features = "", [string]$Out = "$PSScriptRoot\dist")
$ErrorActionPreference = 'Stop'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
# Fuera del proyecto: algunas rutas de compilacion superan los 260 caracteres.
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$env:TEMP\istmora-target" }
$raiz = (rustc --print sysroot).Trim()
# Sin las rutas (ni el nombre de usuario) de este PC dentro del ejecutable.
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo --remap-path-prefix=$env:USERPROFILE\.rustup=rustup --remap-path-prefix=$PSScriptRoot=istmora"
if ((rustc -vV) -match 'host: x86_64-pc-windows-gnu') {
    $env:RUST_LLD = "$raiz\lib\rustlib\x86_64-pc-windows-gnu\bin\rust-lld.exe"
    $dir = "$env:CARGO_TARGET_DIR\herramientas"
    New-Item -ItemType Directory -Force "$dir\ld" | Out-Null
    foreach ($h in @("dlltool", "$dir\dlltool.exe"), @("ld", "$dir\ld\ld.exe")) {
        if (Test-Path $h[1]) { continue }
        rustc -O -o $h[1] "$PSScriptRoot\herramientas\$($h[0]).rs"
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
    }
    # En carpeta aparte: solo para el enlace final, no para el resto.
    $env:ISTMORA_LD_DIR = "$dir\ld"
    $env:PATH = "$dir;$env:PATH"
}
$ErrorActionPreference = 'Continue'
$mas = @(); if ($Features) { $mas = @('--features', $Features) }
Push-Location $PSScriptRoot
if ($Test) { cargo test --release --message-format short -p istmora @mas; $c = $LASTEXITCODE; Pop-Location; exit $c }
cargo build --release --message-format short @mas; $c = $LASTEXITCODE
Pop-Location
if ($c) { exit $c }
New-Item -ItemType Directory -Force $Out | Out-Null
Copy-Item "$env:CARGO_TARGET_DIR\release\istmora.exe" $Out -Force
Copy-Item "$PSScriptRoot\LICENCIAS.txt" $Out -Force
"Listo: $Out\istmora.exe"