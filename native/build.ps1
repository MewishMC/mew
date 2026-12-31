# Builds mew-native.exe and mew-helper.exe into native/dist.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$out = "$PSScriptRoot\dist"
New-Item -ItemType Directory -Force $out | Out-Null
Push-Location "$PSScriptRoot\.."
try {
    go build -tags native -modfile native/helper.mod -trimpath -ldflags '-s -w' -o "$out\mew-helper.exe" .
    Set-Location $PSScriptRoot
    cargo build --release
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    Copy-Item "$target\release\mew-native.exe" $out
} finally { Pop-Location }
