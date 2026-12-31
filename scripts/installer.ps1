# Builds the single installer: the app together with the drivers.
# Result: target\release\bundle\nsis\ds3-app_<version>_x64-setup.exe
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
# Error messages in a program name its source files. The installer is public, so
# the folder of the user must not be among them.
$flags = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
try {
    cargo build --release -p ds3-setup
    if ($LASTEXITCODE) { throw 'ds3-setup was not built' }
    Push-Location app
    try {
        npx --yes '@tauri-apps/cli@2.13.1' build --config installer/tauri.conf.json
        if ($LASTEXITCODE) { throw 'The installer was not built' }
    } finally { Pop-Location }
    foreach ($program in 'ds3-app.exe', 'ds3-setup.exe') {
        $bytes = [IO.File]::ReadAllBytes((Join-Path (Get-Location) "target\release\$program"))
        foreach ($encoding in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
            if ($encoding.GetString($bytes).IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "$program names the folder of the user"
            }
        }
    }
    Get-Item target\release\bundle\nsis\*-setup.exe
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags
    Pop-Location
}
