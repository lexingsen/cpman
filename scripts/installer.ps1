# Builds the Windows installer in dist/ with Inno Setup 6 and writes a SHA-256 file.
#
#   .\scripts\installer.ps1
#   .\scripts\installer.ps1 -Version 0.1.1 -Source target\release
#   .\scripts\installer.ps1 -Iscc "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
#
# The portable zip is produced by package.ps1; this script only wraps an existing
# cpman.exe in the installer.
param(
    [string]$Version = "",
    [string]$Source = "",
    [string]$Iscc = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (-not $Version) {
        $manifest = Get-Content -Raw (Join-Path $root "Cargo.toml")
        $match = [regex]::Match(
            $manifest,
            '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"'
        )
        if (-not $match.Success) {
            throw "could not read the workspace version from Cargo.toml"
        }
        $Version = $match.Groups[1].Value
    }

    $sourceDir = if ($Source) {
        (Resolve-Path $Source).Path
    } else {
        Join-Path $root "target\release"
    }
    $binary = Join-Path $sourceDir "cpman.exe"
    if (-not (Test-Path $binary)) {
        throw "missing binary: $binary"
    }

    $dist = Join-Path $root "dist"
    New-Item -ItemType Directory -Path $dist -Force | Out-Null

    if (-not $Iscc) {
        $candidates = @(
            $env:INNO_SETUP_ISCC,
            (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe"),
            (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe"),
            (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
        ) | Where-Object { $_ }
        $Iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    }
    if (-not $Iscc -or -not (Test-Path $Iscc)) {
        throw "ISCC.exe not found. Install Inno Setup 6 or pass -Iscc / set INNO_SETUP_ISCC."
    }

    $script = Join-Path $root "packaging\windows\cpman.iss"
    & $Iscc "/DCPMAN_VERSION=$Version" "/DCPMAN_SOURCE=$sourceDir" "/DCPMAN_ROOT=$root" "/DCPMAN_OUTPUT=$dist" $script
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup failed with exit code $LASTEXITCODE"
    }

    $name = "cpman-$Version-windows-x86_64-setup.exe"
    $installer = Join-Path $dist $name
    if (-not (Test-Path $installer)) {
        throw "missing installer: $installer"
    }

    $hash = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$installer.sha256", "$hash  $name`n")

    Write-Output "built $installer"
    Write-Output "wrote $installer.sha256"
}
finally {
    Pop-Location
}
