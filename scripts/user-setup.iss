#if Ver < EncodeVer(7,1,1) || Ver >= EncodeVer(7,1,2)
  #error Build Moon Setup with Inno Setup 7.1.1
#endif

#ifdef ProtectedInstall
  #define InstallId "MoonWM.Machine"
  #define InstallKeyName "Software\MoonWM\MachineInstall"
  #define EnvironmentKey "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"
#else
  #define InstallId "MoonWM.User"
  #define InstallKeyName "Software\MoonWM\UserInstall"
  #define EnvironmentKey "Environment"
#endif

[Setup]
AppId={#InstallId}
AppName=Moon
AppVersion={#Version}
AppPublisher=Moon
AppPublisherURL=https://moon.hongy.dev
VersionInfoVersion={#NumericVersion}
VersionInfoProductTextVersion={#Version}
VersionInfoDescription=Moon Setup
SetupIconFile={#Payload}\moon.ico
UninstallDisplayIcon={app}\moon-settings.exe
#ifdef ProtectedInstall
DefaultDirName={commonpf64}\Moon
UsePreviousAppDir=no
PrivilegesRequired=admin
#else
DefaultDirName={userpf}\Moon
PrivilegesRequired=lowest
#endif
DisableDirPage=yes
DisableProgramGroupPage=yes
MinVersion=10.0.22000
SetupArchitecture=x64
ArchitecturesAllowed={#Architecture}
ArchitecturesInstallIn64BitMode={#Architecture}
OutputBaseFilename={#OutputName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern dynamic windows11
ChangesEnvironment=yes
SetupMutex=Global\MoonWM.Setup
CloseApplications=no
RestartApplications=no
#ifdef PublishSigned
SignTool=moon
SignedUninstaller=yes
#define SignFiles "sign"
#else
#define SignFiles ""
#endif

#ifdef ProtectedInstall
#ifndef PublishSigned
[Messages]
ReadyLabel1=Setup installs a local signing certificate so Moon can manage elevated windows and removes it when you uninstall Moon.
#endif
#endif

[Files]
#ifdef ProtectedInstall
Source: "{#Payload}\MoonTrust.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifndef PublishSigned
Source: "{#Payload}\moon.exe"; Flags: dontcopy
Source: "{tmp}\moon.exe"; DestDir: "{app}"; Flags: external ignoreversion
#else
Source: "{#Payload}\moon.exe"; DestDir: "{app}"; Flags: ignoreversion {#SignFiles}
#endif
#else
Source: "{#Payload}\moon.exe"; DestDir: "{app}"; Flags: ignoreversion {#SignFiles}
#endif
Source: "{#Payload}\moon-settings.exe"; DestDir: "{app}"; Flags: ignoreversion {#SignFiles}
Source: "{#Payload}\LICENSE"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#Payload}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Moon"; Filename: "{app}\moon-settings.exe"; Parameters: "--open-moon"; WorkingDir: "{app}"

[Registry]
Root: HKA; Subkey: "{#InstallKeyName}"; ValueType: string; ValueName: "Directory"; ValueData: "{app}"; Flags: uninsdeletevalue uninsdeletekeyifempty
#ifdef ProtectedInstall
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Moon Window Manager"; ValueData: """{app}\moon-settings.exe"" --startup-if-enabled"
#else
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Moon Window Manager"; ValueData: """{app}\moon-settings.exe"" --start-moon"; Check: FirstInstall; Flags: createvalueifdoesntexist
#endif
Root: HKA; Subkey: "{#InstallKeyName}"; ValueType: dword; ValueName: "PathAdded"; ValueData: "1"; Check: AddToPath; Flags: uninsdeletevalue
Root: HKA; Subkey: "{#InstallKeyName}"; ValueType: dword; ValueName: "PathCreated"; ValueData: "1"; Check: CreatePath; Flags: uninsdeletevalue
Root: HKA; Subkey: "{#EnvironmentKey}"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:UpdatedPath}"; Check: AddToPath; Flags: preservestringtype

[Run]
Filename: "{app}\moon-settings.exe"; Parameters: "--open-moon"; Description: "Open Moon"; Flags: postinstall nowait skipifsilent; Check: InstallReady and HasWebView
Filename: "{app}\moon-settings.exe"; Parameters: "--start-moon"; Description: "Start Moon"; Flags: postinstall nowait skipifsilent; Check: InstallReady and not HasWebView
Filename: "https://developer.microsoft.com/microsoft-edge/webview2/consumer/"; Description: "Get Microsoft WebView2 for Moon Settings"; Flags: postinstall shellexec skipifsilent unchecked; Check: InstallReady and not HasWebView

[Code]
const
  InstallKey = '{#InstallKeyName}';
  EnvironmentKeyName = '{#EnvironmentKey}';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunName = 'Moon Window Manager';
  WebViewKey = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
var
  NewInstall, AppendPath, MissingPath: Boolean;
  OperationHandle: THandle;
#ifdef ProtectedInstall
  LegacyHandle: THandle;
  LegacyInstall, LegacyPrepared, BackupsReady, ProvisionAttempted, CopyStarted, Committed, CleanupFailed: Boolean;
#endif

function InstallReady: Boolean;
begin
#ifdef ProtectedInstall
  Result := not CleanupFailed;
#else
  Result := True;
#endif
end;

function HasWebView: Boolean;
var Version: String;
begin
  Result := (RegQueryStringValue(HKLM32, WebViewKey, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, WebViewKey, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function FirstInstall: Boolean;
begin
  Result := NewInstall;
end;

function AddToPath: Boolean;
begin
  Result := AppendPath;
end;

function CreatePath: Boolean;
begin
  Result := MissingPath;
end;

function UpdatedPath(Param: String): String;
begin
  if RegQueryStringValue(HKA, EnvironmentKeyName, 'Path', Result) and (Result <> '') then
    Result := Result + ';';
  Result := Result + ExpandConstant('{app}');
end;

function PathIndex(const Parts: TArrayOfString): Integer;
var I: Integer;
begin
  for I := GetArrayLength(Parts) - 1 downto 0 do
    if CompareText(RemoveBackslashUnlessRoot(RemoveQuotes(Trim(Parts[I]))), ExpandConstant('{app}')) = 0 then begin
      Result := I;
      Exit;
    end;
  Result := -1;
end;

function ProcessIdToSessionId(Pid: LongWord; var Session: LongWord): Boolean;
  external 'ProcessIdToSessionId@kernel32.dll stdcall';
function GetCurrentProcessId: LongWord;
  external 'GetCurrentProcessId@kernel32.dll stdcall';
function CreateOperationMutex(Security: NativeInt; Owned: Boolean; Name: String): THandle;
  external 'CreateMutexW@kernel32.dll stdcall';
function CloseOperationHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';
#ifdef ProtectedInstall
function WaitForOperation(Handle: THandle; Milliseconds: LongWord): LongWord;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function ReleaseOperationMutex(Handle: THandle): Boolean;
  external 'ReleaseMutex@kernel32.dll stdcall';
#endif

function AcquireOperation: String;
var Handle: THandle; Code: Integer;
begin
  Result := '';
  if OperationHandle <> 0 then Exit;
  Handle := CreateOperationMutex(0, False, 'Global\MoonWM.InstallOrRemove');
  Code := DLLGetLastError;
  if (Handle = 0) or (Code = 183) then begin
    if Handle <> 0 then CloseOperationHandle(Handle);
    Result := 'Another Moon installation or removal is in progress. Close it, then retry.';
    Exit;
  end;
  { Windows releases the handle on exit, including after an interrupted operation. }
  OperationHandle := Handle;
#ifdef ProtectedInstall
  { Older installers acquire this mutex with WaitOne, so merely creating the
    named object cannot serialize an in-place migration with them. }
  Handle := CreateOperationMutex(0, False, 'Global\moon-install-v1');
  if Handle <> 0 then begin
    Code := WaitForOperation(Handle, 0);
    if (Code = 0) or (Code = $80) then begin
      LegacyHandle := Handle;
      Exit;
    end;
    CloseOperationHandle(Handle);
  end;
  CloseOperationHandle(OperationHandle);
  OperationHandle := 0;
  Result := 'Another Moon installation or removal is in progress. Close it, then retry.';
#endif
end;

function DesktopSession: LongWord;
var Session: LongWord;
begin
  if not ProcessIdToSessionId(GetCurrentProcessId, Session) then
    RaiseException('Windows could not identify the current desktop session.');
  Result := Session;
end;

function ImageInUse(const Name: String): Boolean;
var Stream: TFileStream;
begin
  Result := False;
  if not FileExists(Name) then Exit;
  try
    Stream := TFileStream.Create(Name, fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

function CloseAppsMessage: String;
begin
  Result := '';
  if CheckForMutexes('Local\moon-v1-' + IntToStr(DesktopSession)) or
     ImageInUse(ExpandConstant('{app}\moon.exe')) then
    Result := 'Choose Exit from the Moon tray menu so Moon can restore your windows, then retry.'
  else if ImageInUse(ExpandConstant('{app}\moon-settings.exe')) then
    Result := 'Close Moon Settings, then retry.';
end;

#ifdef ProtectedInstall
function LegacyStateExists: Boolean;
begin
  { Cleanup removes the backup and receipt before deleting the durable marker. }
  Result := FileExists(ExpandConstant('{app}\installation.json')) or
            RegKeyExists(HKLM, 'Software\MoonWM\LegacyMigration');
end;

function ManagedBinary(Index: Integer): String;
begin
  case Index of
    0: Result := 'MoonTrust.exe';
    1: Result := 'moon.exe';
    2: Result := 'moon-settings.exe';
  end;
end;

function TrustOperation(const Helper, Operation: String): String;
var Code: Integer; Output: TExecOutput;
begin
  Result := '';
  Log('Moon setup helper: ' + Operation);
  try
    if not ExecAndCaptureOutput(Helper, Operation, ExtractFileDir(Helper), SW_HIDE, ewWaitUntilTerminated, Code, Output) then
      Result := SysErrorMessage(Code)
    else if Code <> 0 then begin
      Result := Format('Moon could not complete "%s" (exit code %d).', [Operation, Code]);
      if GetArrayLength(Output.StdErr) <> 0 then Result := Result + #13#10 + StringJoin(#13#10, Output.StdErr);
    end;
  except
    Result := GetExceptionMessage;
  end;
  if Result <> '' then Log(Result);
end;

function PrepareProtectedFiles: String;
var I: Integer; Source, Backup, Helper: String;
begin
  Helper := ExpandConstant('{tmp}\MoonTrust.exe');
  if not FileExists(Helper) then ExtractTemporaryFile('MoonTrust.exe');
  Result := TrustOperation(Helper, 'check');
  if Result <> '' then Exit;
  if LegacyInstall then begin
    Result := TrustOperation(Helper, 'legacy-check');
    if Result <> '' then Exit;
  end;
  if not NewInstall and not BackupsReady then begin
    for I := 0 to 2 do begin
      Source := AddBackslash(ExpandConstant('{app}')) + ManagedBinary(I);
      Backup := AddBackslash(ExpandConstant('{tmp}')) + ManagedBinary(I) + '.previous';
      if FileExists(Source) and not CopyFile(Source, Backup, False) then begin
        Result := 'Windows could not back up ' + Source + '. Close Moon and retry.';
        Exit;
      end;
    end;
    BackupsReady := True;
  end;
  { Check Windows trust before replacing a working installation. A retry always
    starts from the original bundle even if local signing was interrupted. }
  ExtractTemporaryFile('moon.exe');
#ifdef PublishSigned
  Result := TrustOperation(Helper, 'verify-publisher');
#else
  ProvisionAttempted := True;
  Result := TrustOperation(Helper, 'stage');
#endif
end;

function ConflictingUserInstall: Boolean;
var Profiles: TArrayOfString; I: Integer;
begin
  Result := False;
  if not RegGetSubkeyNames(HKU, '', Profiles) then Exit;
  for I := 0 to GetArrayLength(Profiles) - 1 do
    if RegValueExists(HKU, Profiles[I] + '\Software\MoonWM\UserInstall', 'Directory') then begin
      Result := True;
      Exit;
    end;
end;
#else
function OwnsProtectedInstall: Boolean;
var Keys: TArrayOfString; I: Integer; Location, Id, Base: String;
begin
  Result := False;
  if RegValueExists(HKLM64, 'Software\MoonWM\MachineInstall', 'Directory') then begin
    Result := True;
    Exit;
  end;
  if not FileExists(ExpandConstant('{commonpf64}\moon\installation.json')) then Exit;
  Base := 'Software\Microsoft\Windows\CurrentVersion\Uninstall';
  if not RegGetSubkeyNames(HKCU, Base, Keys) then Exit;
  for I := 0 to GetArrayLength(Keys) - 1 do
    if RegQueryStringValue(HKCU, Base + '\' + Keys[I], 'MoonInstallId', Id) and
       (CompareText(Keys[I], 'moon-' + Id) = 0) and
       RegQueryStringValue(HKCU, Base + '\' + Keys[I], 'InstallLocation', Location) and
       (CompareText(Location, ExpandConstant('{commonpf64}\moon')) = 0) then begin
      Result := True;
      Exit;
    end;
end;
#endif

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Current, PreviousDir: String;
#ifdef ProtectedInstall
    PreparingDir: String;
#endif
begin
  Result := AcquireOperation;
  if Result <> '' then Exit;
#ifdef ProtectedInstall
  if CompareText(ExpandConstant('{app}'), ExpandConstant('{commonpf64}\Moon')) <> 0 then begin
    Result := 'This edition requires the Moon folder in Program Files. Run Setup with its default install location.';
    Exit;
  end;
  LegacyInstall := LegacyStateExists;
  if ConflictingUserInstall then begin
    Result := 'Moon is already installed for an individual account. Uninstall that edition from its account in Settings > Apps > Installed apps before installing for this PC.';
    Exit;
  end;
#else
  if OwnsProtectedInstall then begin
    Result := 'Moon is already installed under Program Files. To switch to the per-user edition, remove Moon in Settings > Apps > Installed apps, then retry. Your personal configuration is kept. To update your existing edition, use the UIAccess download.';
    Exit;
  end;
#endif
  Result := CloseAppsMessage;
  if Result <> '' then Exit;
  NewInstall := not RegQueryStringValue(HKA, InstallKey, 'Directory', PreviousDir);
  if not NewInstall and (CompareText(PreviousDir, ExpandConstant('{app}')) <> 0) then begin
    Result := 'Use the existing Moon installation directory to update Moon.';
    Exit;
  end;
#ifdef ProtectedInstall
  if NewInstall and ((DirExists(ExpandConstant('{app}')) and not LegacyInstall) or FileExists(ExpandConstant('{autoprograms}\Moon.lnk'))) and
     not (RegQueryStringValue(HKLM, InstallKey, 'PreparingDirectory', PreparingDir) and
          (CompareText(PreparingDir, ExpandConstant('{app}')) = 0)) then begin
    Result := 'The Moon folder in Program Files or the all-users Moon shortcut already exists. Check which installation owns it before retrying.';
    Exit;
  end;
  if RegQueryStringValue(HKA, RunKey, RunName, Current) and
     (CompareText(Current, '"' + ExpandConstant('{app}\moon-settings.exe') + '" --startup-if-enabled') <> 0) then begin
    Result := 'Another command already uses the Moon Window Manager sign-in entry. Resolve that entry in Windows before retrying.';
    Exit;
  end;
#else
  if NewInstall and (FileExists(ExpandConstant('{app}\moon.exe')) or
     FileExists(ExpandConstant('{app}\moon-settings.exe')) or FileExists(ExpandConstant('{autoprograms}\Moon.lnk'))) then begin
    Result := 'A Moon executable or Start menu shortcut already occupies this location. Move the existing copy before installing.';
    Exit;
  end;
#endif
  Current := '';
  MissingPath := not RegValueExists(HKA, EnvironmentKeyName, 'Path');
  if not MissingPath and not RegQueryStringValue(HKA, EnvironmentKeyName, 'Path', Current) then begin
    Result := 'Windows could not read PATH.';
    Exit;
  end;
  AppendPath := PathIndex(StringSplit(Current, [';'], stAll)) < 0;
  Result := '';
#ifdef ProtectedInstall
  Result := PrepareProtectedFiles;
#endif
end;

function InitializeUninstall: Boolean;
var Message: String;
begin
  Message := AcquireOperation;
  if Message = '' then Message := CloseAppsMessage;
#ifndef ProtectedInstall
  if (Message = '') and FileExists(ExpandConstant('{localappdata}\moon\journal-v1-session') + IntToStr(DesktopSession) + '.json') then
    Message := 'Moon has a saved window recovery record. Open Moon from Start, then choose Exit from its tray menu before removing it.';
#endif
  Result := Message = '';
  if not Result then
    SuppressibleMsgBox(Message, mbInformation, MB_OK, IDOK);
end;

#ifdef ProtectedInstall
procedure CurStepChanged(Step: TSetupStep);
var Error: String;
begin
  if Step = ssInstall then begin
    if LegacyInstall then begin
      LegacyPrepared := True;
      Error := TrustOperation(ExpandConstant('{tmp}\MoonTrust.exe'), 'legacy-prepare');
      if Error = '' then Error := CloseAppsMessage;
      if Error <> '' then begin
        SuppressibleMsgBox(Error, mbError, MB_OK, IDOK);
        Abort;
      end;
    end;
    if NewInstall and not RegWriteStringValue(HKLM, InstallKey, 'PreparingDirectory', ExpandConstant('{app}')) then begin
      SuppressibleMsgBox('Windows could not record the pending Moon installation. Check access to the machine registry and retry.', mbError, MB_OK, IDOK);
      Abort;
    end;
    CopyStarted := True;
  end;
  if Step <> ssPostInstall then Exit;
  { Inno has committed the new applications and uninstaller. Never roll them back
    because retiring a previous certificate needs another attempt. }
  Committed := True;
  RegDeleteValue(HKLM, InstallKey, 'PreparingDirectory');
  Error := TrustOperation(ExpandConstant('{tmp}\MoonTrust.exe'), 'commit');
  if (Error = '') and LegacyInstall then
    Error := TrustOperation(ExpandConstant('{tmp}\MoonTrust.exe'), 'legacy-commit');
  CleanupFailed := Error <> '';
  if CleanupFailed then
    SuppressibleMsgBox('Moon is installed. Run Setup again to finish the upgrade.' + #13#10 + Error, mbError, MB_OK, IDOK);
end;

function GetCustomSetupExitCode: Integer;
begin
  if CleanupFailed then Result := 1 else Result := 0;
end;

procedure RollbackProtectedInstall;
var I: Integer; Source, Dest, Error: String;
begin
  if Committed then Exit;
  if BackupsReady and CopyStarted then begin
    for I := 0 to 2 do begin
      Source := AddBackslash(ExpandConstant('{tmp}')) + ManagedBinary(I) + '.previous';
      Dest := AddBackslash(ExpandConstant('{app}')) + ManagedBinary(I);
      if FileExists(Source) and not CopyFile(Source, Dest, False) then
        SuppressibleMsgBox('Windows could not restore ' + Dest + '. Run Moon Setup again to repair it.', mbError, MB_OK, IDOK);
    end;
  end;
  if LegacyPrepared then begin
    Error := TrustOperation(ExpandConstant('{tmp}\MoonTrust.exe'), 'legacy-rollback');
    if Error <> '' then SuppressibleMsgBox(Error, mbError, MB_OK, IDOK);
  end;
  if ProvisionAttempted then begin
    Error := TrustOperation(ExpandConstant('{tmp}\MoonTrust.exe'), 'rollback');
    if Error <> '' then SuppressibleMsgBox(Error, mbError, MB_OK, IDOK);
  end;
  if NewInstall and CopyStarted and (LegacyInstall or not DirExists(ExpandConstant('{app}'))) and not FileExists(ExpandConstant('{autoprograms}\Moon.lnk')) then begin
    RegDeleteValue(HKLM, InstallKey, 'PreparingDirectory');
    RegDeleteKeyIfEmpty(HKLM, InstallKey);
  end;
end;

procedure ReleaseProtectedOperation;
begin
  if LegacyHandle <> 0 then begin
    ReleaseOperationMutex(LegacyHandle);
    CloseOperationHandle(LegacyHandle);
    LegacyHandle := 0;
  end;
  if OperationHandle <> 0 then begin
    CloseOperationHandle(OperationHandle);
    OperationHandle := 0;
  end;
end;

procedure DeinitializeSetup;
begin
  try
    RollbackProtectedInstall;
  finally
    ReleaseProtectedOperation;
  end;
end;

procedure DeinitializeUninstall;
begin
  ReleaseProtectedOperation;
end;
#endif

function RegGetValue(Root: NativeInt; Key, Name: String; Flags: LongWord; var Kind: LongWord; Data, Size: NativeInt): LongInt;
  external 'RegGetValueW@advapi32.dll stdcall';

procedure CurUninstallStepChanged(Step: TUninstallStep);
var Value, Updated: String; Parts: TArrayOfString; Added, Created, Kind: LongWord; I, Index: Integer;
begin
  if Step <> usUninstall then Exit;
#ifdef ProtectedInstall
  { Run the installer-pinned bytes from the uninstaller's private directory.
    A damaged installation must never supply the code that runs elevated. }
  Updated := ExpandConstant('{tmp}\MoonTrust.exe');
  Value := '';
  try
    if CopyFile(ExpandConstant('{app}\MoonTrust.exe'), Updated, True) then Value := GetSHA256OfFile(Updated);
  except
    Log(GetExceptionMessage);
  end;
  if CompareText(Value, '{#HelperSHA256}') <> 0 then begin
    SuppressibleMsgBox('The Moon removal helper is missing or has changed. Run Moon Setup to repair the installation, then uninstall again.', mbError, MB_OK, IDOK);
    Abort;
  end;
  if LegacyStateExists then begin
    Value := TrustOperation(Updated, 'legacy-commit');
    if Value <> '' then begin
      SuppressibleMsgBox(Value, mbError, MB_OK, IDOK);
      Abort;
    end;
  end;
  Value := TrustOperation(Updated, 'remove');
  if Value <> '' then begin
    SuppressibleMsgBox(Value, mbError, MB_OK, IDOK);
    Abort;
  end;
  RegDeleteValue(HKLM, InstallKey, 'PreparingDirectory');
  if RegQueryStringValue(HKA, RunKey, RunName, Value) and
     (CompareText(Value, '"' + ExpandConstant('{app}\moon-settings.exe') + '" --startup-if-enabled') = 0) then
#else
  if RegQueryStringValue(HKA, RunKey, RunName, Value) and
     (CompareText(Value, '"' + ExpandConstant('{app}\moon-settings.exe') + '" --start-moon') = 0) then
#endif
    RegDeleteValue(HKA, RunKey, RunName);
  if not RegQueryDWordValue(HKA, InstallKey, 'PathAdded', Added) or (Added <> 1) then Exit;
  if not RegQueryStringValue(HKA, EnvironmentKeyName, 'Path', Value) then Exit;
  Parts := StringSplit(Value, [';'], stAll);
  Index := PathIndex(Parts);
  if Index < 0 then Exit;
  for I := Index to GetArrayLength(Parts) - 2 do Parts[I] := Parts[I + 1];
  SetArrayLength(Parts, GetArrayLength(Parts) - 1);
  Updated := StringJoin(';', Parts);
  if (Updated = '') and RegQueryDWordValue(HKA, InstallKey, 'PathCreated', Created) and (Created = 1) then begin
    RegDeleteValue(HKA, EnvironmentKeyName, 'Path');
    Exit;
  end;
  { Query the current type without expanding any other program's %variables%. }
#ifdef ProtectedInstall
  if RegGetValue(-2147483646, EnvironmentKeyName, 'Path', $10000006, Kind, 0, 0) = 0 then begin
#else
  if RegGetValue(-2147483647, EnvironmentKeyName, 'Path', $10000006, Kind, 0, 0) = 0 then begin
#endif
    if Kind = 2 then RegWriteExpandStringValue(HKA, EnvironmentKeyName, 'Path', Updated)
    else RegWriteStringValue(HKA, EnvironmentKeyName, 'Path', Updated);
  end;
end;
