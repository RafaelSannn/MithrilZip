[CmdletBinding(SupportsShouldProcess)]
param(
    [ValidateSet('Install', 'Remove', 'Plan', 'InstallerEntries')]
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
$extensions = '.7z', '.zip', '.zipx', '.rar', '.tar', '.gz', '.gzip', '.tgz', '.bz2', '.tbz', '.tbz2', '.xz', '.txz', '.zst', '.tzst', '.cab', '.iso', '.wim', '.esd', '.001', '.arj', '.lzh', '.rpm', '.deb', '.dmg', '.vhd', '.vhdx', '.vmdk', '.squashfs'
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

if ($Action -eq 'InstallerEntries') {
    $installed = 'MithrilZip.InstalledActions'
    $application = "$classes\Applications\MithrilZip.exe"
    $archiveType = "$classes\MithrilZip.Archive"
    'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "MithrilZip"; Flags: uninsdeletekey' -f $application
    'Root: HKCU; Subkey: "{0}\shell\open\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" -- ""%1"""' -f $application
    'Root: HKCU; Subkey: "{0}"; ValueType: string; ValueData: "MithrilZip"; Flags: uninsdeletekey' -f $archiveType
    'Root: HKCU; Subkey: "{0}\DefaultIcon"; ValueType: string; ValueData: "{{app}}\mithrilzip.ico"' -f $archiveType
    'Root: HKCU; Subkey: "{0}\shell\open\command"; ValueType: string; ValueData: """{{app}}\MithrilZip.exe"" -- ""%1"""' -f $archiveType
    foreach ($extension in $extensions) {
        'Root: HKCU; Subkey: "{0}\SupportedTypes"; ValueType: string; ValueName: "{1}"; ValueData: ""' -f $application, $extension
        'Root: HKCU; Subkey: "{0}\{1}\OpenWithProgIds"; ValueType: string; ValueName: "MithrilZip.Archive"; ValueData: ""; Flags: uninsdeletevalue' -f $classes, $extension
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
