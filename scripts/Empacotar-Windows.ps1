[CmdletBinding()]
param(
    [string]$Cargo = 'cargo',
    [string]$Target,
    [string]$Repository = $env:MITHRILZIP_RELEASE_REPOSITORY,
    [ValidatePattern('^[0-9A-Fa-f]{40}$')][string]$SigningThumbprint,
    [uri]$TimestampUrl,
    [string]$SignTool = 'signtool.exe',
    [switch]$SkipBuild,
    [switch]$SkipPackage
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $versionLine = Select-String -LiteralPath 'Cargo.toml' -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"' | Select-Object -First 1
    if (!$versionLine) { throw 'Expected a stable version in Cargo.toml.' }
    $version = $versionLine.Matches[0].Groups[1].Value
    if ($SigningThumbprint -and (!$TimestampUrl -or !$TimestampUrl.IsAbsoluteUri -or $TimestampUrl.Scheme -ne 'https')) {
        throw 'Signing requires an HTTPS RFC 3161 timestamp URL.'
    }
    if ($SigningThumbprint) {
        $signer = (Get-Command $SignTool -CommandType Application -ErrorAction Stop).Source
    }
    if ($Repository) { $env:MITHRILZIP_RELEASE_REPOSITORY = $Repository }
    if (!$SkipBuild) {
        $arguments = @('build', '--release', '--locked')
        if ($Target) { $arguments += @('--target', $Target) }
        & $Cargo @arguments
        if ($LASTEXITCODE -ne 0) { throw 'Rust build failed.' }
    }

    $release = if ($Target) { "target\$Target\release" } else { 'target\release' }
    $binary = Get-Item -LiteralPath (Join-Path $release 'mithrilzip.exe')
    $package = "dist\MithrilZip-v$version-win-x64"
    $engine = Join-Path $package 'engine'
    New-Item -ItemType Directory -Path $package, $engine -Force | Out-Null
    $application = Join-Path $package 'MithrilZip.exe'
    Copy-Item -LiteralPath $binary.FullName -Destination $application -Force
    if ($SigningThumbprint) {
        & $signer sign /sha1 $SigningThumbprint /fd SHA256 /tr $TimestampUrl.AbsoluteUri /td SHA256 $application
        if ($LASTEXITCODE -ne 0) { throw 'Authenticode signing failed for MithrilZip.exe.' }
        & $signer verify /pa /tw $application
        if ($LASTEXITCODE -ne 0) { throw 'Signature verification failed for MithrilZip.exe.' }
    }
    $overlayDir = $env:MITHRILZIP_OVERLAY_DIR
    $appDisplayName = 'MithrilZip'
    $setupBaseName = 'MithrilZip-Setup-win-x64'
    $setupIcon = $null
    $appIcoSource = 'assets\mithrilzip.ico'
    $rarIcoSource = 'assets\mithrilzip-rar.ico'
    if ($overlayDir) {
        $editionToml = Join-Path $overlayDir 'edition.toml'
        if (Test-Path -LiteralPath $editionToml -PathType Leaf) {
            $nameMatch = Select-String -LiteralPath $editionToml -Pattern '^\s*product_name\s*=\s*"([^"]+)"' | Select-Object -First 1
            if ($nameMatch) {
                $appDisplayName = $nameMatch.Matches[0].Groups[1].Value
                $slug = ($appDisplayName -replace '\s+', '-' -replace '[^A-Za-z0-9._-]', '')
                if ($slug) { $setupBaseName = "$slug-Setup-win-x64" }
            }
        }
        $overlayIco = Join-Path $overlayDir 'assets\mithrilzip.ico'
        if (Test-Path -LiteralPath $overlayIco -PathType Leaf) {
            $appIcoSource = (Resolve-Path -LiteralPath $overlayIco).Path
            $setupIcon = $appIcoSource
        }
        $overlayRarIco = Join-Path $overlayDir 'assets\mithrilzip-rar.ico'
        if (Test-Path -LiteralPath $overlayRarIco -PathType Leaf) {
            $rarIcoSource = (Resolve-Path -LiteralPath $overlayRarIco).Path
        }
    }
    Copy-Item -LiteralPath $appIcoSource -Destination (Join-Path $package 'mithrilzip.ico') -Force
    Copy-Item -LiteralPath $rarIcoSource -Destination (Join-Path $package 'mithrilzip-rar.ico') -Force
    Copy-Item -LiteralPath 'README.md' -Destination $package -Force
    Copy-Item -LiteralPath 'LICENSE' -Destination $package -Force
    Copy-Item -LiteralPath 'TRADEMARKS.md' -Destination $package -Force
    Copy-Item -LiteralPath 'THIRD_PARTY_LICENSES.md' -Destination $package -Force
    & (Join-Path $PSScriptRoot 'New-ArchiveIcons.ps1') -Package $package
    foreach ($file in '7z.exe', '7z.dll', 'License.txt', '7z2606-src.7z', 'DOC\copying.txt') {
        Copy-Item -LiteralPath (Join-Path '.tools\7zip' $file) -Destination $engine -Force
    }
    if (Test-Path -LiteralPath 'docs\index.html') { Copy-Item -LiteralPath 'docs' -Destination $package -Recurse -Force }
    if ($SkipPackage) {
        Get-Item -LiteralPath $package
        return
    }
    $compiler = Join-Path $root '.tools\inno\ISCC.exe'
    if (!(Test-Path -LiteralPath $compiler)) { throw 'Run scripts/Preparar-InnoSetup.ps1 before packaging.' }
    $payload = (Resolve-Path -LiteralPath $package).Path
    $output = (Resolve-Path -LiteralPath 'dist').Path
    $registryData = Join-Path $output 'explorer-entries.iss'
    $registryLines = @(& (Join-Path $PSScriptRoot 'Menu-Explorer.ps1') -Action InstallerEntries)
    [IO.File]::WriteAllLines($registryData, [string[]]$registryLines, [Text.UTF8Encoding]::new($true))
    $setupArguments = @("/DAppVersion=$version", "/DPayload=$payload", "/DRegistryData=$registryData", "/DAppDisplayName=$appDisplayName", "/DSetupBaseName=$setupBaseName", "/O$output", '/Q')
    if ($setupIcon) { $setupArguments += "/DSetupIcon=$setupIcon" }
    if ($SigningThumbprint) {
        $escapedSigner = $signer.Replace('$', '$$')
        $escapedTimestamp = $TimestampUrl.AbsoluteUri.Replace('$', '$$')
        $signingCommand = '$q{0}$q sign /sha1 {1} /fd SHA256 /tr $q{2}$q /td SHA256 $f' -f $escapedSigner, $SigningThumbprint, $escapedTimestamp
        $setupArguments += @('/DSignArtifacts=1', "-sMithrilZipRelease=$signingCommand")
    }
    & $compiler @setupArguments 'integration\windows\MithrilZip.iss'
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }

    $files = Get-Item -LiteralPath (Join-Path 'dist' "$setupBaseName.exe")
    if ($SigningThumbprint) {
        & $signer verify /pa /tw $files.FullName
        if ($LASTEXITCODE -ne 0) { throw 'Signature verification failed for the installer.' }
    }
    $checksums = foreach ($file in $files) {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $file.Name
    }
    Set-Content -LiteralPath 'dist\SHA256SUMS.txt' -Value $checksums -Encoding ascii
    $files
} finally {
    Pop-Location
}
