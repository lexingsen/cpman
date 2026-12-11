# Builds the portable Windows zip in dist/ together with a SHA-256 file.
#
#   .\scripts\package.ps1
#   .\scripts\package.ps1 -Version 0.1.1
#   .\scripts\package.ps1 -Cargo D:\ServBay\bin\cargo.cmd -SkipBuild
#   .\scripts\package.ps1 -Installer        # also build the Inno Setup installer
param(
    [string]$Version = "",
    [string]$Target = "",
    [string]$Cargo = "cargo",
    [switch]$SkipBuild,
    [switch]$Installer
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

    $buildArgs = @("build", "--release", "--locked", "-p", "cpman")
    if ($Target) {
        $buildArgs += @("--target", $Target)
    }
    if (-not $SkipBuild) {
        & $Cargo @buildArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    }

    $arch = if ($Target -match "aarch64") { "arm64" } elseif ($Target -match "i686") { "x86" } else { "x86_64" }
    $name = "cpman-$Version-windows-$arch"
    $dist = Join-Path $root "dist"
    $stage = Join-Path $dist $name
    $binary = if ($Target) {
        Join-Path $root "target/$Target/release/cpman.exe"
    } else {
        Join-Path $root "target/release/cpman.exe"
    }

    if (-not (Test-Path $binary)) {
        throw "missing binary: $binary"
    }

    Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    New-Item -ItemType Directory -Path $dist -Force | Out-Null

    Copy-Item $binary (Join-Path $stage "cpman.exe")
    Copy-Item (Join-Path $root "README.md"), (Join-Path $root "LICENSE") $stage
    Copy-Item (Join-Path $root "skills/cpman/SKILL.md") (Join-Path $stage "SKILL.md")
    Copy-Item (Join-Path $root "assets/icons/cpman.ico") $stage
    Copy-Item (Join-Path $root "assets/icons/png/cpman-256.png") (Join-Path $stage "cpman.png")

    $archive = Join-Path $dist "$name.zip"
    Remove-Item $archive -Force -ErrorAction SilentlyContinue
    Compress-Archive -Path $stage -DestinationPath $archive -CompressionLevel Optimal

    $hash = (Get-FileHash $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    [System.IO.File]::WriteAllText("$archive.sha256", "$hash  $name.zip`n")

    Write-Output "built $archive"
    Write-Output "wrote $archive.sha256"

    if ($Installer) {
        if ($Target -and $Target -notmatch "x86_64") {
            throw "the Windows installer is only produced for x86_64 (target: $Target)"
        }
        & (Join-Path $PSScriptRoot "installer.ps1") -Version $Version -Source (Split-Path -Parent $binary)
    }
}
finally {
    Pop-Location
}
