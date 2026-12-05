; MacroForge installer (Inno Setup 6). Per-user: no administrator rights needed.

#ifndef AppVersion
  #define AppVersion "1.0.1"
#endif
#ifndef TargetDir
  #define TargetDir "..\target"
#endif

[Setup]
AppId={{FC6DAB34-C3D3-429A-9885-4B4BEC4445A4}
AppName=MacroForge
AppVersion={#AppVersion}
AppVerName=MacroForge {#AppVersion}
AppPublisher=Zheer Khalid
AppPublisherURL=https://zheer.dev
AppSupportURL=https://github.com/zheerkhalid/macroforge
AppUpdatesURL=https://github.com/zheerkhalid/macroforge/releases
DefaultDirName={autopf}\MacroForge
DefaultGroupName=MacroForge
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=MacroForge-Setup
SetupIconFile={#TargetDir}\macroforge.ico
UninstallDisplayIcon={app}\MacroForge.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
LicenseFile=..\LICENSE
VersionInfoVersion={#AppVersion}
VersionInfoCompany=Zheer Khalid (zheer.dev)
VersionInfoDescription=MacroForge Setup

[Tasks]
Name: "startup"; Description: "Start MacroForge when I sign in to Windows (it runs in the notification area)"; GroupDescription: "Start-up:"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#TargetDir}\release\MacroForge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\MacroForge"; Filename: "{app}\MacroForge.exe"
Name: "{group}\Uninstall MacroForge"; Filename: "{uninstallexe}"
Name: "{autodesktop}\MacroForge"; Filename: "{app}\MacroForge.exe"; Tasks: desktopicon

[Registry]
; The same value the "Start with Windows" switch in Settings writes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "MacroForge"; ValueData: """{app}\MacroForge.exe"" --background --login"; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\MacroForge.exe"; Description: "{cm:LaunchProgram,MacroForge}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Ask MacroForge to exit (its hooks end with it); then make sure it is gone.
Filename: "{app}\MacroForge.exe"; Parameters: "--quit"; Flags: runhidden; RunOnceId: "QuitMacroForge"
Filename: "{cmd}"; Parameters: "/C timeout /T 2 /NOBREAK >NUL & taskkill /IM MacroForge.exe /F"; Flags: runhidden; RunOnceId: "KillMacroForge"

[Code]
// Before files are replaced on an upgrade: ask a running MacroForge to exit.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  Exe: String;
begin
  Result := '';
  Exe := ExpandConstant('{app}\MacroForge.exe');
  if FileExists(Exe) then
  begin
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Sleep(1500);
  end;
end;

// Settings in %LOCALAPPDATA%\MacroForge are kept on uninstall unless the
// user says otherwise. The startup value is always removed.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'MacroForge');
    DataDir := ExpandConstant('{localappdata}\MacroForge');
    if DirExists(DataDir) and not UninstallSilent then
      if MsgBox('Also delete your MacroForge settings (macros, snippets, remaps, run log)?' + #13#10 + DataDir,
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
  end;
end;
