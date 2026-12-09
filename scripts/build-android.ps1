[CmdletBinding()]
param([string]$Ndk = $env:ANDROID_NDK_HOME)

$ErrorActionPreference = 'Stop'
if (!$Ndk) { throw 'Pass -Ndk with the unpacked Windows Android NDK path.' }
$bin = Join-Path $Ndk 'toolchains/llvm/prebuilt/windows-x86_64/bin'
$clang = Join-Path $bin 'aarch64-linux-android24-clang.cmd'
$ar = Join-Path $bin 'llvm-ar.exe'
if (!(Test-Path -LiteralPath $clang) -or !(Test-Path -LiteralPath $ar)) {
    throw "Missing ARM64 API 24 NDK compiler or archiver in $bin"
}

# Scope cross-compilation settings to this invocation.
$settings = @{
    CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
    CC_aarch64_linux_android = $clang
    AR_aarch64_linux_android = $ar
}
$previous = @{}
Push-Location (Join-Path $PSScriptRoot '..')
try {
    foreach ($key in $settings.Keys) {
        $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        [Environment]::SetEnvironmentVariable($key, $settings[$key], 'Process')
    }
    cargo build --locked --release --target aarch64-linux-android -p nexrelay -p nexrelay-android
    if ($LASTEXITCODE) { throw 'Android build failed' }
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
    }
    Pop-Location
}
