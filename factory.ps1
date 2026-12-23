#requires -Version 5.1
<#
.SYNOPSIS
  Windows launcher for the container-native Software Factory stack.

.DESCRIPTION
  Mirrors the Linux `./factory` launcher using Podman Machine and Compose:
  builds/starts the stack, waits for Core health, and opens Factory Office
  directly in the browser. No code or login is required.
  It owns no Factory authority and holds no credentials.
#>
param(
    [Parameter(Position = 0)]
    [ValidateSet("open")]
    [string]$Command = "open"
)

$ErrorActionPreference = "Stop"

function Require-Command([string]$Name) {
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        throw "Required command '$Name' was not found in PATH. Install Podman Desktop/Podman Machine with the WSL2 backend and a Compose provider."
    }
}

function Invoke-Compose {
    param([Parameter(ValueFromRemainingArguments = $true)][string[]]$ComposeArgs)
    & podman compose @ComposeArgs
    if ($LASTEXITCODE -ne 0) {
        throw "podman compose $($ComposeArgs -join ' ') failed with exit code $LASTEXITCODE"
    }
}

Require-Command "podman"

if (-not (Test-Path (Join-Path $PSScriptRoot "compose.yaml"))) {
    throw "compose.yaml was not found next to factory.ps1. Run this launcher from the repository checkout."
}

if (-not $env:PODMAN_COMPOSE_PROVIDER) {
    $podmanCompose = Get-Command "podman-compose" -ErrorAction SilentlyContinue
    if ($podmanCompose) {
        $env:PODMAN_COMPOSE_PROVIDER = $podmanCompose.Source
    }
}

Push-Location $PSScriptRoot
try {
    Write-Host "Building and starting Software Factory (podman compose up -d --build)..."
    Invoke-Compose "up" "-d" "--build"

    Write-Host "Waiting for Factory Core health..."
    $healthy = $false
    for ($attempt = 0; $attempt -lt 180; $attempt++) {
        & podman compose exec -T core curl -fsS --connect-timeout 3 --max-time 5 `
            -H "Host: localhost:8765" http://core-control:8765/health *> $null
        if ($LASTEXITCODE -eq 0) {
            $healthy = $true
            break
        }
        Start-Sleep -Seconds 1
    }
    if (-not $healthy) {
        throw "Factory Core did not become healthy. Inspect logs with: podman compose logs core"
    }

    $port = if ($env:FACTORY_PORT) { $env:FACTORY_PORT } else { "8893" }
    $officeUrl = "http://127.0.0.1:$port"
    Write-Host "Opening Factory Office at $officeUrl"
    Write-Host "Factory Office opens directly; no code or login is required."
    try {
        Start-Process $officeUrl | Out-Null
    } catch {
        Write-Host "Open this address in your browser: $officeUrl"
    }
} finally {
    Pop-Location
}
