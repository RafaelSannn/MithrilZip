[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Install', 'Remove', 'Plan', 'InstallerEntries', 'ArchiveFormats')]
    [string]$Action = 'Plan',
    [string]$Executable = (Join-Path $PSScriptRoot 'MithrilZip.exe'),
    [ValidateSet('pt-BR', 'en', 'es')]
    [string]$Language = $(
        $uiName = (Get-UICulture).Name
        if ($uiName -like 'pt*') { 'pt-BR' }
        elseif ($uiName -like 'es*') { 'es' }
        else { 'en' }
    )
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
$compressAppliesTo = 'NOT (' + (($extensions | ForEach-Object { 'System.FileExtension:="' + $_ + '"' }) -join ' OR ') + ')'
$translations = @{
    'pt-BR' = @('Extrair aqui (inteligente)', 'Extrair aqui', 'Extrair para uma pasta', 'Extrair para…', 'Abrir arquivo', 'Testar integridade', 'SHA-256', 'Compactar com MithrilZip…')
    'en' = @('Extract here (smart)', 'Extract here', 'Extract to a folder', 'Extract to…', 'Open archive', 'Test integrity', 'SHA-256', 'Compress with MithrilZip…')
    'es' = @('Extraer aquí (inteligente)', 'Extraer aquí', 'Extraer en una carpeta', 'Extraer en…', 'Abrir archivo', 'Probar integridad', 'SHA-256', 'Comprimir con MithrilZip…')
}
$labels = $translations[$Language]
$verbs = @('--extract-smart', '--extract-here', '--extract-folder', '--extract', '--', '--test', '--hash')
$verbIcons = @('icons\action-extract.ico', 'icons\action-extract.ico', 'icons\action-folder.ico', 'icons\action-folder.ico', 'mithrilzip.ico', 'icons\action-test.ico', 'icons\action-hash.ico')
# ECF_SEPARATORBEFORE (0x20 = 32) groups Extraction | Open | Verify (Test integrity + SHA-256).
$separatorBefore = @(4, 5)

function Set-MithrilZipKey([string]$Path, [hashtable]$Values) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Path)
    try {
        foreach ($property in $Values.GetEnumerator()) {
            if ($property.Value -is [int]) {
                $key.SetValue([string]$property.Name, [int]$property.Value, [Microsoft.Win32.RegistryValueKind]::DWord)
            } else {
                $key.SetValue([string]$property.Name, [string]$property.Value, [Microsoft.Win32.RegistryValueKind]::String)
            }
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
    'Root: HKCU; Subkey: "{0}\shell"; ValueType: string; ValueData: "open"' -f $application
    'Root: HKCU; Subkey: "{0}\shell\open\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" -- ""%1"""' -f $application
    $fileTypes = @(@{ ProgId = $archiveType; Label = 'MithrilZip'; Icon = 'mithrilzip.ico' }) + $formats
    foreach ($fileType in $fileTypes) {
        $key = "$classes\$($fileType.ProgId)"
        $label = if ($fileType.ProgId -eq $archiveType) { $fileType.Label } else { "$($fileType.Label) (MithrilZip)" }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueData: "{1}"; Flags: uninsdeletekey' -f $key, $label
        'Root: HKCU; Subkey: "{0}\DefaultIcon"; ValueType: string; ValueData: "{{app}}\{1},0"' -f $key, $fileType.Icon
        'Root: HKCU; Subkey: "{0}\shell"; ValueType: string; ValueData: "open"' -f $key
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
        'Root: HKCU; Subkey: "{0}"; ValueType: none; ValueName: "Position"; Flags: deletevalue; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "ExtendedSubCommandsKey"; ValueData: "{1}"; Tasks: explorer' -f $key, $installed
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: explorer' -f $key
    }
    'Root: HKCU; Subkey: "{0}\{1}"; Flags: uninsdeletekey; Tasks: explorer' -f $classes, $installed
    for ($index = 0; $index -lt $verbs.Count; $index++) {
        $key = "$classes\$installed\shell\{0:D2}" -f $index
        foreach ($entry in $translations.GetEnumerator()) {
            'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MUIVerb"; ValueData: "{1}"; Tasks: explorer; Languages: {2}' -f $key, $entry.Value[$index], $locale[$entry.Key]
        }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "Icon"; ValueData: "{{app}}\{1}"; Tasks: explorer' -f $key, $verbIcons[$index]
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: explorer' -f $key
        if ($index -in $separatorBefore) {
            'Root: HKCU; Subkey: "{0}"; ValueType: dword; ValueName: "CommandFlags"; ValueData: "32"; Tasks: explorer' -f $key
        }
        'Root: HKCU; Subkey: "{0}\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" {1} ""%1"""; Tasks: explorer' -f $key, $verbs[$index]
    }
    foreach ($key in $compress) {
        $isAllFiles = $key -eq "$classes\*\shell\MithrilZip.Compress"
        $key += '.Setup'
        foreach ($entry in $translations.GetEnumerator()) {
            'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "MUIVerb"; ValueData: "{1}"; Flags: uninsdeletekey; Tasks: explorer; Languages: {2}' -f $key, $entry.Value[7], $locale[$entry.Key]
        }
        'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "Icon"; ValueData: "{{app}}\mithrilzip.ico"; Tasks: explorer' -f $key
        'Root: HKCU; Subkey: "{0}"; ValueType: none; ValueName: "Position"; Flags: deletevalue; Tasks: explorer' -f $key
        if ($isAllFiles) {
            'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "AppliesTo"; ValueData: "{1}"; Tasks: explorer' -f $key, $compressAppliesTo.Replace('"', '""')
        }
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
    $verbIconPath = Join-Path $app.DirectoryName $verbIcons[$index]
    $verbIcon = if (Test-Path -LiteralPath $verbIconPath) { $verbIconPath } else { $icon }
    $props = @{ MUIVerb = $labels[$index]; Icon = $verbIcon; MultiSelectModel = 'Single' }
    if ($index -in $separatorBefore) { $props.CommandFlags = 0x20 }
    Set-MithrilZipKey $key $props
    Set-MithrilZipKey "$key\command" @{ '' = ('"{0}" {1} "%1"' -f $app.FullName, $verbs[$index]) }
}
foreach ($key in $entries) {
    Set-MithrilZipKey $key @{ '' = ''; MUIVerb = 'MithrilZip'; Icon = $icon; ExtendedSubCommandsKey = $group; MultiSelectModel = 'Single' }
    $regKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($key, $true)
    if ($regKey) {
        try { $regKey.DeleteValue('Position', $false) } finally { $regKey.Dispose() }
    }
}
foreach ($key in $compress) {
    $props = @{ MUIVerb = $labels[7]; Icon = $icon; MultiSelectModel = 'Single' }
    if ($key -eq "$classes\*\shell\MithrilZip.Compress") { $props.AppliesTo = $compressAppliesTo }
    Set-MithrilZipKey $key $props
    $regKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($key, $true)
    if ($regKey) {
        try { $regKey.DeleteValue('Position', $false) } finally { $regKey.Dispose() }
    }
    Set-MithrilZipKey "$key\command" @{ '' = ('"{0}" --add "%1"' -f $app.FullName) }
}
