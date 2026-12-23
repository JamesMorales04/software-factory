#requires -Version 5.1
<#
.SYNOPSIS
  Thin Windows wrapper for the Rust factory-launcher.exe.

.DESCRIPTION
  Locates the compiled launcher and forwards all arguments/environment
  unchanged. The launcher itself enforces WSL2/Podman Machine preflight,
  WSL2 ext4 path translation and secret boundaries. This wrapper contains no
  Factory authority, container logic or credentials.
#>
$ErrorActionPreference = "Stop"

if ($env:FACTORY_LAUNCHER_BIN) {
    $launcher = $env:FACTORY_LAUNCHER_BIN
} elseif (Test-Path -LiteralPath (Join-Path $PSScriptRoot "factory-launcher.exe")) {
    $launcher = Join-Path $PSScriptRoot "factory-launcher.exe"
} else {
    $built = Join-Path $PSScriptRoot "target\release\factory-launcher.exe"
    if (Test-Path -LiteralPath $built) {
        $launcher = $built
    } else {
        throw "factory-launcher.exe was not found. Build it with 'cargo build -p factory-cli --bin factory-launcher' on Windows or set FACTORY_LAUNCHER_BIN."
    }
}

$location = Get-Location
if ($location.Provider.Name -eq "FileSystem") {
    # Transport only: the Rust launcher validates and translates this path.
    $env:FACTORY_LAUNCHER_WINDOWS_CWD = $location.ProviderPath
}

& $launcher @args
exit $LASTEXITCODE
