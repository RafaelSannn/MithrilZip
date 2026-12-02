#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef Payload
  #error Payload is required
#endif

[CustomMessages]
ptbr.ExplorerMenu=Adicionar o submenu MithrilZip ao Explorer
en.ExplorerMenu=Add the MithrilZip submenu to Explorer
es.ExplorerMenu=Añadir el submenú MithrilZip al Explorador
ptbr.BatchSendTo=MithrilZip - Extrair em lote
en.BatchSendTo=MithrilZip - Batch extract
es.BatchSendTo=MithrilZip - Extraer en lote

[Setup]
AppId={{D8CA96F3-C5FD-4482-96D8-A050B4DE7FCD}
AppName=MithrilZip
AppVersion={#AppVersion}
AppPublisher=RafaelSannn
AppPublisherURL=https://github.com/RafaelSannn
VersionInfoVersion={#AppVersion}
VersionInfoProductName=MithrilZip
DefaultDirName={localappdata}\Programs\MithrilZip
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=MithrilZip-Setup-win-x64
SetupIconFile=..\..\assets\mithrilzip.ico
UninstallDisplayIcon={app}\MithrilZip.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
AppMutex=Local\MithrilZip.Application
SetupMutex=Local\MithrilZip.Setup
ChangesAssociations=yes
LanguageDetectionMethod=uilanguage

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

[Run]
Filename: "{app}\MithrilZip.exe"; Description: "MithrilZip"; Flags: nowait postinstall skipifsilent

[Code]
function OpenProcess(DesiredAccess: Cardinal; InheritHandle: Boolean; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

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
