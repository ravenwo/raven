param(
    [ValidatePattern('^[A-Za-z0-9-]+$')]
    [string]$BundleName = "win-x64",
    [string]$CertificateThumbprint = $env:RAVEN_SIGN_CERT,
    [string]$PfxPath = $env:RAVEN_SIGN_PFX,
    [string]$PfxPassword = $env:RAVEN_SIGN_PFX_PASSWORD,
    [switch]$SelfSigned
)

$ErrorActionPreference = "Stop"

$repository = Split-Path -Parent $PSScriptRoot
Push-Location $repository
try {
    $plugins = Join-Path $repository "plugins-wasm"
    if (-not (Test-Path -LiteralPath (Join-Path $plugins "Cargo.toml"))) {
        $git = Get-Command git -ErrorAction SilentlyContinue
        if (-not $git) {
            throw "The plugins-wasm folder is missing. Clone the repository with git and run: git submodule update --init --recursive"
        }
        Write-Output "Fetching the Raven plugins submodule..."
        & $git.Source -C $repository submodule update --init --recursive
        if ($LASTEXITCODE -ne 0) {
            throw "Could not fetch the plugins-wasm submodule from https://github.com/ravenwo/plugins.git."
        }
    }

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

    $signTool = $null
    $signArgs = @()
    if ($SelfSigned) {
        $certificate = Get-ChildItem -Path Cert:\CurrentUser\My -CodeSigningCert |
            Where-Object { $_.Subject -eq "CN=Raven Local Signing" -and $_.NotAfter -gt (Get-Date) } |
            Sort-Object NotAfter -Descending | Select-Object -First 1
        if (-not $certificate) {
            $certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=Raven Local Signing" -FriendlyName "Raven Local Signing" -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddYears(3) -KeyUsage DigitalSignature
        }
        $CertificateThumbprint = $certificate.Thumbprint
    }
    if ($CertificateThumbprint) {
        $signArgs = @("sign", "/sha1", $CertificateThumbprint, "/fd", "SHA256")
    } elseif ($PfxPath) {
        if (-not (Test-Path -LiteralPath $PfxPath)) {
            throw "Signing certificate $PfxPath was not found."
        }
        $signArgs = @("sign", "/f", $PfxPath, "/fd", "SHA256")
        if ($PfxPassword) {
            $signArgs += @("/p", $PfxPassword)
        }
    }
    if ($signArgs.Count -gt 0) {
        $signTool = Join-Path $kitRoot "bin\$($kitVersion.Name)\x64\signtool.exe"
        if (-not (Test-Path -LiteralPath $signTool)) {
            $signTool = Get-ChildItem -LiteralPath (Join-Path $kitRoot "bin") -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
                Where-Object { $_.Directory.Name -eq "x64" } |
                Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
                Select-Object -First 1 -ExpandProperty FullName
        }
        if (-not $signTool -or -not (Test-Path -LiteralPath $signTool)) {
            throw "signtool.exe from the Windows SDK is required to sign Raven."
        }
        $timestamp = $env:RAVEN_SIGN_TIMESTAMP_URL
        if (-not $timestamp) {
            $timestamp = "http://timestamp.digicert.com"
        }
        if ($timestamp -ne "none") {
            $signArgs += @("/tr", $timestamp, "/td", "SHA256")
        }
    }
    function Sign-Raven([string]$Path) {
        if (-not $signTool) {
            return
        }
        & $signTool @signArgs $Path
        if ($LASTEXITCODE -ne 0) {
            throw "Signing $Path failed with exit code $LASTEXITCODE."
        }
    }

    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) {
        throw "Raven release build failed with exit code $LASTEXITCODE."
    }
    cargo build --release -p raven-launcher --bin RavenBootstrap --features bootstrap
    if ($LASTEXITCODE -ne 0) {
        throw "Raven bootstrap build failed with exit code $LASTEXITCODE."
    }
    Sign-Raven (Join-Path $repository "target\release\RavenBootstrap.exe")
    Sign-Raven (Join-Path $repository "target\release\raven_loader.dll")

    $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $payload = Join-Path $repository "target\installer-payload-$stamp"
    $payloadPlugins = Join-Path $payload "plugins"
    $payloadThemes = Join-Path $payload "themes"
    New-Item -ItemType Directory -Path $payloadPlugins -Force | Out-Null
    New-Item -ItemType Directory -Path $payloadThemes -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "target\release\RavenBootstrap.exe") -Destination $payload -Force
    Copy-Item -LiteralPath (Join-Path $repository "target\release\raven_loader.dll") -Destination $payload -Force
    $themeSource = Join-Path $repository "themes"
    $themeFiles = @(Get-ChildItem -LiteralPath $themeSource -Filter "*.theme.css" -File -ErrorAction SilentlyContinue)
    if ($themeFiles.Count -eq 0) {
        throw "No built-in themes (*.theme.css) were found in $themeSource."
    }
    foreach ($themeFile in $themeFiles) {
        Copy-Item -LiteralPath $themeFile.FullName -Destination $payloadThemes -Force
    }
    $wasmDirs = Get-ChildItem -LiteralPath (Join-Path $repository "plugins-wasm") -Directory |
        Where-Object { $_.Name -notin @("target", "out") -and (Test-Path -LiteralPath (Join-Path $_.FullName "Cargo.toml")) } |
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
    Sign-Raven (Join-Path $repository "target\release\RavenInstaller.exe")

    $bundle = Join-Path $repository "outputs\Raven-preview\$BundleName-installer-$stamp"
    New-Item -ItemType Directory -Path $bundle -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "target\release\RavenInstaller.exe") -Destination $bundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "README.md") -Destination $bundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "LICENSE") -Destination $bundle -Force
    $licenseBundle = Join-Path $bundle "third_party\licenses"
    New-Item -ItemType Directory -Path $licenseBundle -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repository "third_party\licenses\retour-BSD-2-Clause.txt") -Destination $licenseBundle -Force
    Copy-Item -LiteralPath (Join-Path $repository "vendor\sunhook\LICENSE") -Destination (Join-Path $licenseBundle "sunhook-MIT.txt") -Force
    if ($signTool) {
        Write-Output "Signed installer, bootstrap, and loader with certificate $CertificateThumbprint."
    }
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
