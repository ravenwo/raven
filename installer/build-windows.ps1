param(
    [ValidatePattern('^[A-Za-z0-9-]+$')]
    [string]$BundleName = "win-x64"
)

$ErrorActionPreference = "Stop"

$repository = Split-Path -Parent $PSScriptRoot
Push-Location $repository
try {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path -LiteralPath $vswhere)) {
        throw "Visual Studio Build Tools with the x64 C++ workload is required."
    }
    $vsInstall = & $vswhere -latest -products "*" -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vsInstall) {
        $candidate = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\2022\BuildTools"
        if (Test-Path -LiteralPath (Join-Path $candidate "VC\Tools\MSVC")) {
            $vsInstall = $candidate
        } else {
            throw "Install Visual Studio Build Tools 2022 with the C++ x64 workload before building Raven."
        }
    }

    $vcRoot = Join-Path $vsInstall "VC\Tools\MSVC"
    $vcVersion = Get-ChildItem -LiteralPath $vcRoot -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1
    $kitRoot = "${env:ProgramFiles(x86)}\Windows Kits\10"
    $kitVersion = Get-ChildItem -LiteralPath (Join-Path $kitRoot "Lib") -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1
    if (-not $vcVersion -or -not $kitVersion) {
        throw "The MSVC x64 linker and Windows SDK were not found."
    }

    $env:PATH = "$(Join-Path $vcVersion.FullName 'bin\Hostx64\x64');$env:PATH"
    $env:LIB = "$(Join-Path $vcVersion.FullName 'lib\x64');$(Join-Path $kitVersion.FullName 'ucrt\x64');$(Join-Path $kitVersion.FullName 'um\x64')"
    $env:INCLUDE = "$(Join-Path $vcVersion.FullName 'include');$(Join-Path $kitRoot "Include\$($kitVersion.Name)\ucrt");$(Join-Path $kitRoot "Include\$($kitVersion.Name)\um");$(Join-Path $kitRoot "Include\$($kitVersion.Name)\shared");$(Join-Path $kitRoot "Include\$($kitVersion.Name)\winrt");$(Join-Path $kitRoot "Include\$($kitVersion.Name)\cppwinrt")"

    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) {
        throw "Raven release build failed with exit code $LASTEXITCODE."
    }
    cargo build --release -p raven-launcher --bin RavenBootstrap --features bootstrap
    if ($LASTEXITCODE -ne 0) {
        throw "Raven bootstrap build failed with exit code $LASTEXITCODE."
    }

    $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $payload = Join-Path $repository "target\installer-payload-$stamp"
    $payloadPlugins = Join-Path $payload "plugins"
    New-Item -ItemType Directory -Path $payloadPlugins -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "target\release\RavenBootstrap.exe") -Destination $payload -Force
    Copy-Item -LiteralPath (Join-Path $repository "target\release\raven_loader.dll") -Destination $payload -Force
    $wasmDirs = Get-ChildItem -LiteralPath (Join-Path $repository "plugins-wasm") -Directory |
        Where-Object { $_.Name -notin @("target", "out") } |
        ForEach-Object { "plugins-wasm\$($_.Name)" }
    if ($wasmDirs) {
        & (Join-Path $repository "target\release\raven-plugin-pack.exe") @wasmDirs --out $payloadPlugins
        if ($LASTEXITCODE -ne 0) {
            throw "Wasm plugin build failed with exit code $LASTEXITCODE."
        }
    }

    $previousPayload = $env:RAVEN_PAYLOAD_DIR
    $env:RAVEN_PAYLOAD_DIR = $payload
    cargo build --release -p raven-launcher --bin RavenInstaller --features installer
    if ($LASTEXITCODE -ne 0) {
        throw "Self-contained Raven installer build failed with exit code $LASTEXITCODE."
    }
    if ($null -eq $previousPayload) {
        Remove-Item Env:RAVEN_PAYLOAD_DIR -ErrorAction SilentlyContinue
    } else {
        $env:RAVEN_PAYLOAD_DIR = $previousPayload
    }

    $bundle = Join-Path $repository "outputs\Raven-preview\$BundleName-installer-$stamp"
    New-Item -ItemType Directory -Path $bundle -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "target\release\RavenInstaller.exe") -Destination $bundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "README.md") -Destination $bundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "LICENSE") -Destination $bundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "NOTICE.md") -Destination $bundle -Force
    $docsBundle = Join-Path $bundle "docs"
    New-Item -ItemType Directory -Path $docsBundle -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "docs\installation.md") -Destination $docsBundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "docs\architecture.md") -Destination $docsBundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "docs\feature-parity.md") -Destination $docsBundle -Force
    $licenseBundle = Join-Path $bundle "third_party\licenses"
    New-Item -ItemType Directory -Path $licenseBundle -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "third_party\licenses\retour-BSD-2-Clause.txt") -Destination $licenseBundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "vendor\sunhook\LICENSE") -Destination (Join-Path $licenseBundle "sunhook-MIT.txt") -Force

    Copy-Item -LiteralPath (Join-Path $repository "docs\windows-bootstrap.md") -Destination $docsBundle -Force
    Write-Output "Self-contained Raven installer package: $bundle"
}
finally {
    if ($null -ne $previousPayload) {
        $env:RAVEN_PAYLOAD_DIR = $previousPayload
    } elseif (Test-Path Env:RAVEN_PAYLOAD_DIR) {
        Remove-Item Env:RAVEN_PAYLOAD_DIR -ErrorAction SilentlyContinue
    }
    Pop-Location
}
