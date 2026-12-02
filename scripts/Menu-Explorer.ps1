[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Install', 'Remove', 'Plan', 'InstallerEntries', 'ArchiveFormats')]
    [string]$Action = 'Plan',
    [string]$Executable = (Join-Path $PSScriptRoot 'MithrilZip.exe'),
    [ValidateSet('pt-BR', 'en', 'es')]
    [string]$Language = $(switch ([Globalization.CultureInfo]::CurrentUICulture.TwoLetterISOLanguageName) {
        'pt' { 'pt-BR' }
        'es' { 'es' }
        default { 'en' }
    })
)

$ErrorActionPreference = 'Stop'
$classes = 'Software\Classes'
$group = 'MithrilZip.ArchiveActions'
$formats = @(
    @{ Id = '7z'; Label = '7Z'; Extensions = @('.7z') }
    @{ Id = 'Zip'; Label = 'ZIP'; Extensions = @('.zip') }
    @{ Id = 'Zipx'; Label = 'ZIPX'; Extensions = @('.zipx') }
    @{ Id = 'Rar'; Label = 'RAR'; Extensions = @('.rar') }
    @{ Id = 'Tar'; Label = 'TAR'; Extensions = @('.tar') }
    @{ Id = 'Gzip'; Label = 'GZ'; Extensions = @('.gz', '.gzip', '.tgz') }
    @{ Id = 'Bzip2'; Label = 'BZ2'; Extensions = @('.bz2', '.tbz', '.tbz2') }
    @{ Id = 'Xz'; Label = 'XZ'; Extensions = @('.xz', '.txz') }
    @{ Id = 'Zstd'; Label = 'ZST'; Extensions = @('.zst', '.tzst') }
    @{ Id = 'Cab'; Label = 'CAB'; Extensions = @('.cab') }
    @{ Id = 'Iso'; Label = 'ISO'; Extensions = @('.iso') }
    @{ Id = 'Wim'; Label = 'WIM'; Extensions = @('.wim') }
    @{ Id = 'Esd'; Label = 'ESD'; Extensions = @('.esd') }
    @{ Id = 'Split'; Label = '001'; Extensions = @('.001') }
    @{ Id = 'Arj'; Label = 'ARJ'; Extensions = @('.arj') }
    @{ Id = 'Lzh'; Label = 'LZH'; Extensions = @('.lzh') }
    @{ Id = 'Rpm'; Label = 'RPM'; Extensions = @('.rpm') }
    @{ Id = 'Deb'; Label = 'DEB'; Extensions = @('.deb') }
    @{ Id = 'Dmg'; Label = 'DMG'; Extensions = @('.dmg') }
    @{ Id = 'Vhd'; Label = 'VHD'; Extensions = @('.vhd') }
    @{ Id = 'Vhdx'; Label = 'VHDX'; Extensions = @('.vhdx') }
    @{ Id = 'Vmdk'; Label = 'VMDK'; Extensions = @('.vmdk') }
    @{ Id = 'Squashfs'; Label = 'SQFS'; Extensions = @('.squashfs') }
)
foreach ($format in $formats) {
    $format.ProgId = "MithrilZip.$($format.Id)"
    $format.Icon = if ($format.Id -eq 'Rar') { 'mithrilzip-rar.ico' } else { "icons\$($format.Id.ToLowerInvariant()).ico" }
}
$extensions = @($formats | ForEach-Object { $_.Extensions })
$entries = @($extensions | ForEach-Object { "$classes\SystemFileAssociations\$_\shell\MithrilZip" })
$compress = @("$classes\*\shell\MithrilZip.Compress", "$classes\Directory\shell\MithrilZip.Compress")
$translations = @{
    'pt-BR' = @('Abrir arquivo', 'Testar integridade', 'Extrair para…', 'Extrair aqui', 'Extrair aqui (inteligente)', 'Extrair para uma pasta', 'SHA-256', 'Compactar com MithrilZip…')
    'en' = @('Open archive', 'Test integrity', 'Extract to…', 'Extract here', 'Extract here (smart)', 'Extract to a folder', 'SHA-256', 'Compress with MithrilZip…')
    'es' = @('Abrir archivo', 'Probar integridad', 'Extraer en…', 'Extraer aquí', 'Extraer aquí (inteligente)', 'Extraer en una carpeta', 'SHA-256', 'Comprimir con MithrilZip…')
}
$labels = $translations[$Language]
$verbs = @('--', '--test', '--extract', '--extract-here', '--extract-smart', '--extract-folder', '--hash')

function Set-MithrilZipKey([string]$Path, [hashtable]$Values) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Path)
    try {
        foreach ($property in $Values.GetEnumerator()) {
            $key.SetValue([string]$property.Name, [string]$property.Value, [Microsoft.Win32.RegistryValueKind]::String)
        }
    } finally {
        $key.Dispose()
    }
}

if ($Action -eq 'Plan') {
    [pscustomobject]@{ Scope = 'HKCU'; Language = $Language; ArchiveTypes = $extensions.Count; Commands = $labels -join ' | ' }
    return
}

if ($Action -eq 'ArchiveFormats') {
    $formats
    return
}

if ($Action -eq 'InstallerEntries') {
    $installed = 'MithrilZip.InstalledActions'
    $application = "$classes\Applications\MithrilZip.exe"
    $capabilities = 'Software\MithrilZip\Capabilities'
    $archiveType = 'MithrilZip.Archive'
    'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "MithrilZip"; Flags: uninsdeletekey' -f $application
    'Root: HKCU; Subkey: "{0}\DefaultIcon"; ValueType: string; ValueData: "{{app}}\mithrilzip.ico,0"' -f $application
    'Root: HKCU; Subkey: "{0}\shell\open\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" -- ""%1"""' -f $application
    $fileTypes = @(@{ ProgId = $archiveType; Label = 'MithrilZip'; Icon = 'mithrilzip.ico' }) + $formats
    foreach ($fileType in $fileTypes) {
        $key = "$classes\$($fileType.ProgId)"
        $label = if ($fileType.ProgId -eq $archiveType) { $fileType.Label } else { "$($fileType.Label) (MithrilZip)" }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueData: "{1}"; Flags: uninsdeletekey' -f $key, $label
        'Root: HKCU; Subkey: "{0}\DefaultIcon"; ValueType: string; ValueData: "{{app}}\{1},0"' -f $key, $fileType.Icon
        'Root: HKCU; Subkey: "{0}\shell\open\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" -- ""%1"""' -f $key
    }
    'Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "MithrilZip"; ValueData: "{0}"; Flags: uninsdeletevalue' -f $capabilities
    'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "ApplicationName"; ValueData: "MithrilZip"; Flags: uninsdeletekey' -f $capabilities
    'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{{app}}\mithrilzip.ico,0"' -f $capabilities
    $descriptions = @{ ptbr = 'Gerenciador de arquivos compactados'; en = 'Archive manager'; es = 'Gestor de archivos comprimidos' }
    foreach ($entry in $descriptions.GetEnumerator()) {
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "{1}"; Languages: {2}' -f $capabilities, $entry.Value, $entry.Key
    }
    foreach ($format in $formats) {
        foreach ($extension in $format.Extensions) {
            'Root: HKCU; Subkey: "{0}\FileAssociations"; ValueType: string; ValueName: "{1}"; ValueData: "{2}"' -f $capabilities, $extension, $format.ProgId
            'Root: HKCU; Subkey: "{0}\SupportedTypes"; ValueType: string; ValueName: "{1}"; ValueData: ""' -f $application, $extension
            'Root: HKCU; Subkey: "{0}\{1}\OpenWithProgIds"; ValueType: none; ValueName: "{2}"; Flags: deletevalue' -f $classes, $extension, $archiveType
            'Root: HKCU; Subkey: "{0}\{1}\OpenWithProgIds"; ValueType: string; ValueName: "{2}"; ValueData: ""; Flags: uninsdeletevalue' -f $classes, $extension, $format.ProgId
        }
    }
    $locale = @{ 'pt-BR' = 'ptbr'; 'en' = 'en'; 'es' = 'es' }
    foreach ($key in $entries) {
        $key += '.Setup'
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MUIVerb"; ValueData: "MithrilZip"; Flags: uninsdeletekey; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "Icon"; ValueData: "{{app}}\mithrilzip.ico"; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "ExtendedSubCommandsKey"; ValueData: "{1}"; Tasks: explorer' -f $key, $installed
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: explorer' -f $key
    }
    'Root: HKCU; Subkey: "{0}\{1}"; Flags: uninsdeletekey; Tasks: explorer' -f $classes, $installed
    for ($index = 0; $index -lt $verbs.Count; $index++) {
        $key = "$classes\$installed\shell\{0:D2}" -f $index
        foreach ($entry in $translations.GetEnumerator()) {
            'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MUIVerb"; ValueData: "{1}"; Tasks: explorer; Languages: {2}' -f $key, $entry.Value[$index], $locale[$entry.Key]
        }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" {1} ""%1"""; Tasks: explorer' -f $key, $verbs[$index]
    }
    foreach ($key in $compress) {
        $key += '.Setup'
        foreach ($entry in $translations.GetEnumerator()) {
            'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MUIVerb"; ValueData: "{1}"; Flags: uninsdeletekey; Tasks: explorer; Languages: {2}' -f $key, $entry.Value[7], $locale[$entry.Key]
        }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "Icon"; ValueData: "{{app}}\mithrilzip.ico"; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" --add ""%1"""; Tasks: explorer' -f $key
    }
    return
}

if ($Action -eq 'Remove') {
    if ($PSCmdlet.ShouldProcess('HKCU\Software\Classes\MithrilZip', 'Remove MithrilZip context menu')) {
        foreach ($key in ($entries + $compress + "$classes\$group")) {
            [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($key, $false)
        }
    }
    return
}

$app = Get-Item -LiteralPath $Executable
if ($app.PSIsContainer -or $app.Extension -ne '.exe') { throw 'Select the MithrilZip executable.' }
if (!$PSCmdlet.ShouldProcess('HKCU\Software\Classes\MithrilZip', 'Install MithrilZip context menu')) { return }

$iconFile = Join-Path $app.DirectoryName 'mithrilzip.ico'
$icon = if (Test-Path -LiteralPath $iconFile) { $iconFile } else { $app.FullName }
for ($index = 0; $index -lt $verbs.Count; $index++) {
    $key = "$classes\$group\shell\{0:D2}" -f $index
    Set-MithrilZipKey $key @{ MUIVerb = $labels[$index]; MultiSelectModel = 'Single' }
    Set-MithrilZipKey "$key\command" @{ '' = ('"{0}" {1} "%1"' -f $app.FullName, $verbs[$index]) }
}
foreach ($key in $entries) {
    Set-MithrilZipKey $key @{ '' = ''; MUIVerb = 'MithrilZip'; Icon = $icon; ExtendedSubCommandsKey = $group; MultiSelectModel = 'Single' }
}
foreach ($key in $compress) {
    Set-MithrilZipKey $key @{ MUIVerb = $labels[7]; Icon = $icon; MultiSelectModel = 'Single' }
    Set-MithrilZipKey "$key\command" @{ '' = ('"{0}" --add "%1"' -f $app.FullName) }
}
