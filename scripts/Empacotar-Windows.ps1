[CmdletBinding()]
param(
    [string]$Cargo = 'cargo',
    [string]$Target,
    [string]$Repository = $env:MITHRILZIP_RELEASE_REPOSITORY,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $versionLine = Select-String -LiteralPath 'Cargo.toml' -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"' | Select-Object -First 1
    if (!$versionLine) { throw 'Expected a stable version in Cargo.toml.' }
    $version = $versionLine.Matches[0].Groups[1].Value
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
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $package 'MithrilZip.exe') -Force
    Copy-Item -LiteralPath 'assets\mithrilzip.ico', 'scripts\Menu-Explorer.ps1', 'README.md' -Destination $package -Force
    foreach ($file in '7z.exe', '7z.dll', 'License.txt', '7z2606-src.7z', 'DOC\copying.txt') {
        Copy-Item -LiteralPath (Join-Path '.tools\7zip' $file) -Destination $engine -Force
    }
    if (Test-Path -LiteralPath 'docs\index.html') { Copy-Item -LiteralPath 'docs' -Destination $package -Recurse -Force }
    $zip = 'dist\MithrilZip-Portable-win-x64.zip'
    Compress-Archive -LiteralPath $package -DestinationPath $zip -CompressionLevel Optimal -Force
    $compiler = Join-Path $root '.tools\inno\ISCC.exe'
    if (!(Test-Path -LiteralPath $compiler)) { throw 'Run scripts/Preparar-InnoSetup.ps1 before packaging.' }
    $payload = (Resolve-Path -LiteralPath $package).Path
    $output = (Resolve-Path -LiteralPath 'dist').Path
    $registryData = Join-Path $output 'explorer-entries.iss'
    $registryLines = @(& (Join-Path $PSScriptRoot 'Menu-Explorer.ps1') -Action InstallerEntries)
    [IO.File]::WriteAllLines($registryData, [string[]]$registryLines, [Text.UTF8Encoding]::new($true))
    & $compiler "/DAppVersion=$version" "/DPayload=$payload" "/DRegistryData=$registryData" "/O$output" '/Q' 'integration\windows\MithrilZip.iss'
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }

    $files = Get-Item -LiteralPath $zip, 'dist\MithrilZip-Setup-win-x64.exe'
    $checksums = foreach ($file in $files) {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $file.Name
    }
    Set-Content -LiteralPath 'dist\SHA256SUMS.txt' -Value $checksums -Encoding ascii
    $files
} finally {
    Pop-Location
}
