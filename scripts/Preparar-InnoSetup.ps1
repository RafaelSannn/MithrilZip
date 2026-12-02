$ErrorActionPreference = 'Stop'
$workspace = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $workspace '.tools'
$inno = Join-Path $tools 'inno'
$compiler = Join-Path $inno 'ISCC.exe'
if (Test-Path -LiteralPath $compiler) { return }

New-Item -ItemType Directory -Path $tools -Force | Out-Null
$installer = Join-Path $tools 'innosetup-6.7.3.exe'
$expected = '9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732'
if (!(Test-Path -LiteralPath $installer) -or (Get-FileHash -LiteralPath $installer).Hash -ne $expected) {
    Invoke-WebRequest -Uri 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_3/innosetup-6.7.3.exe' -OutFile $installer -UseBasicParsing
}
if ((Get-FileHash -LiteralPath $installer).Hash -ne $expected) { throw 'Invalid Inno Setup checksum.' }
$setup = Start-Process -FilePath $installer -ArgumentList @('/PORTABLE=1', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', ('/DIR="' + $inno + '"')) -WindowStyle Hidden -Wait -PassThru
if ($setup.ExitCode -ne 0 -or !(Test-Path -LiteralPath $compiler)) { throw "Inno Setup compiler installation failed ($($setup.ExitCode))." }
