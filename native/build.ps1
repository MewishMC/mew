# Builds mew-native.exe and mew-helper.exe into native/dist.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$out = "$PSScriptRoot\dist"
New-Item -ItemType Directory -Force $out | Out-Null
Push-Location "$PSScriptRoot\.."
try {
    go build -tags native -modfile native/helper.mod -trimpath -ldflags "-s -w $(if ($env:MEW_VERSION) { "-X main.currentVersion=$env:MEW_VERSION" })" -o "$out\mew-helper.exe" .
    Set-Location $PSScriptRoot
    cargo build --release
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    Copy-Item "$target\release\mew-native.exe" $out
    # The one file a release needs for the app to update itself.
    Compress-Archive -Force "$out\mew-native.exe", "$out\mew-helper.exe" "$out\mew-native.zip"
} finally { Pop-Location }
