$ErrorActionPreference = 'Stop'
$project = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$engine = Join-Path $project '.tools\7zip'
New-Item -ItemType Directory -Path $engine -Force | Out-Null

$release = 'https://github.com/ip7z/7zip/releases/download/26.06'

function Get-VerifiedAsset([string]$Name, [string]$Hash) {
    $path = Join-Path $engine $Name
    if (!(Test-Path -LiteralPath $path) -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $Hash) {
        Invoke-WebRequest -Uri "$release/$Name" -OutFile $path -UseBasicParsing
    }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $Hash) {
        throw "SHA-256 diferente do publicado pelo 7-Zip para $Name."
    }
    return $path
}

$extra = Get-VerifiedAsset '7z2606-extra.7z' '396c180f12d2247c24b0b1fcd482c6fc2a2700f61211ffede1061dd971f5e104'
$installer = Get-VerifiedAsset '7z2606-x64.exe' '9b697f65ecc2d9b0152f5ee96d72dde522a7827690349d9307935dacf40f42ec'
$source = Get-VerifiedAsset '7z2606-src.7z' 'e0364d39e8208557d939472c9a12d02ed1c12f45ca402e3b408bcaa63b36dd93'

& tar.exe -xf $extra -C $engine 'x64/7za.exe'
if ($LASTEXITCODE -ne 0) { throw 'Falha ao extrair a ferramenta auxiliar do 7-Zip.' }

& (Join-Path $engine 'x64\7za.exe') x -y -bso0 -bsp0 "-o$engine" -- $installer '7z.exe' '7z.dll' 'License.txt'
if ($LASTEXITCODE -ne 0) { throw 'Falha ao extrair o motor do 7-Zip.' }

& tar.exe -xf $source -C $engine 'DOC/copying.txt'
if ($LASTEXITCODE -ne 0) { throw 'Falha ao extrair a licenca GNU LGPL do 7-Zip.' }

Write-Host "Motor do 7-Zip 26.06 disponivel em $engine"
