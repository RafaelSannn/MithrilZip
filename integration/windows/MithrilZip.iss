#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef Payload
  #error Payload is required
#endif
#ifndef AppDisplayName
  #define AppDisplayName "MithrilZip"
#endif
#ifndef SetupBaseName
  #define SetupBaseName "MithrilZip-Setup-win-x64"
#endif
#ifndef SetupIcon
  #define SetupIcon "..\..\assets\mithrilzip.ico"
#endif

[CustomMessages]
ptbr.ExplorerMenu=Adicionar o submenu MithrilZip ao Explorer
en.ExplorerMenu=Add the MithrilZip submenu to Explorer
es.ExplorerMenu=Añadir el submenú MithrilZip al Explorador
ptbr.BatchSendTo=MithrilZip - Extrair em lote
en.BatchSendTo=MithrilZip - Batch extract
es.BatchSendTo=MithrilZip - Extraer en lote
ptbr.QuickZipSendTo=MithrilZip - Compactar em ZIP
en.QuickZipSendTo=MithrilZip - Compress to ZIP
es.QuickZipSendTo=MithrilZip - Comprimir en ZIP
ptbr.Quick7zSendTo=MithrilZip - Compactar em 7z
en.Quick7zSendTo=MithrilZip - Compress to 7z
es.Quick7zSendTo=MithrilZip - Comprimir en 7z

[Setup]
AppId={{D8CA96F3-C5FD-4482-96D8-A050B4DE7FCD}
AppName={#AppDisplayName}
AppVersion={#AppVersion}
AppPublisher=RafaelSannn
AppPublisherURL=https://github.com/RafaelSannn
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppDisplayName}
DefaultDirName={localappdata}\Programs\MithrilZip
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename={#SetupBaseName}
SetupIconFile={#SetupIcon}
UninstallDisplayName={#AppDisplayName}
UninstallDisplayIcon={app}\MithrilZip.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
AppMutex=Local\MithrilZip.Application
SetupMutex=Local\MithrilZip.Setup
ChangesAssociations=yes
LanguageDetectionMethod=uilanguage
#ifdef SignArtifacts
SignTool=MithrilZipRelease
SignedUninstaller=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "managed-install"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: "explorer"; Description: "{cm:ExplorerMenu}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Registry]
#include RegistryData

[Icons]
Name: "{userprograms}\MithrilZip"; Filename: "{app}\MithrilZip.exe"; IconFilename: "{app}\mithrilzip.ico"
Name: "{userdesktop}\MithrilZip"; Filename: "{app}\MithrilZip.exe"; IconFilename: "{app}\mithrilzip.ico"; Tasks: desktopicon
Name: "{usersendto}\{cm:BatchSendTo}"; Filename: "{app}\MithrilZip.exe"; Parameters: "--extract-batch --"; IconFilename: "{app}\mithrilzip.ico"; Tasks: explorer
Name: "{usersendto}\{cm:QuickZipSendTo}"; Filename: "{app}\MithrilZip.exe"; Parameters: "--quick-zip --"; IconFilename: "{app}\mithrilzip.ico"; Tasks: explorer
Name: "{usersendto}\{cm:Quick7zSendTo}"; Filename: "{app}\MithrilZip.exe"; Parameters: "--quick-7z --"; IconFilename: "{app}\mithrilzip.ico"; Tasks: explorer

[Run]
Filename: "{app}\MithrilZip.exe"; Description: "MithrilZip"; Flags: nowait postinstall skipifsilent
Filename: "{app}\MithrilZip.exe"; Flags: nowait skipifnotsilent; Check: HasRelaunchParam

[Code]
function OpenProcess(DesiredAccess: Cardinal; InheritHandle: Boolean; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function HasRelaunchParam(): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if UpperCase(ParamStr(I)) = '/RELAUNCH' then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

function InitializeSetup(): Boolean;
var
  ParentPid: Integer;
  ParentHandle: THandle;
begin
  Result := True;
  ParentPid := StrToIntDef(ExpandConstant('{param:MITHRILZIPWAIT|0}'), 0);
  if ParentPid > 0 then
  begin
    ParentHandle := OpenProcess($00100000, False, ParentPid);
    if ParentHandle <> 0 then
    begin
      Result := WaitForSingleObject(ParentHandle, 30000) = 0;
      CloseHandle(ParentHandle);
    end;
  end;
end;
