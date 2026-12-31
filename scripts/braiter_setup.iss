; Inno Setup 6 installer script for Braiter (.bag) v1.0.0 (Windows x64, zero external toolchains, no admin required)

[Setup]
AppId={{B74E29A1-5C38-4F6D-9E12-8A4C72F01000}
AppName=Braiter Programming Language
AppVersion=1.0.0
AppVerName=Braiter v1.0.0
AppPublisher=tafei69
AppPublisherURL=https://tafei69.github.io/braiter/
AppSupportURL=https://github.com/tafei69/braiter/issues
AppUpdatesURL=https://github.com/tafei69/braiter/releases
DefaultDirName={localappdata}\Braiter
DefaultGroupName=Braiter
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=braiter.ico
UninstallDisplayIcon={app}\braiter.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
ChangesAssociations=yes
OutputDir=..\dist
OutputBaseFilename=BraiterSetup-1.0.0-win-x64

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "addtopath"; Description: "Add Braiter compiler (braiter, braiter_selfhost) to User PATH"; Flags: checkedonce
Name: "assocbag"; Description: "Associate .bag files with Braiter Source File"; Flags: checkedonce
Name: "installvscode"; Description: "Install VS Code Braiter extension (tafei69.braiter)"; Flags: checkedonce; Check: HasVSCode

[Files]
Source: "..\dist\braiter-v1.0.0-win-x64\bin\*"; DestDir: "{app}\bin"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\braiter-v1.0.0-win-x64\runtime\*"; DestDir: "{app}\runtime"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\braiter-v1.0.0-win-x64\examples\*"; DestDir: "{app}\examples"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\braiter-v1.0.0-win-x64\benchmarks\*"; DestDir: "{app}\benchmarks"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\braiter-v1.0.0-win-x64\editors\vscode\braiter-1.0.0.vsix"; DestDir: "{app}\editors\vscode"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "braiter.ico"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Software\Classes\.bag"; ValueType: string; ValueName: ""; ValueData: "Braiter.SourceFile"; Tasks: assocbag; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.bag"; ValueType: string; ValueName: "Content Type"; ValueData: "text/plain"; Tasks: assocbag; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.bag"; ValueType: string; ValueName: "PerceivedType"; ValueData: "text"; Tasks: assocbag; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\Braiter.SourceFile"; ValueType: string; ValueName: ""; ValueData: "Braiter Source File"; Tasks: assocbag; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Braiter.SourceFile\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\braiter.ico,0"; Tasks: assocbag

[Run]
Filename: "cmd.exe"; Parameters: "/c code --install-extension ""{app}\editors\vscode\braiter-1.0.0.vsix"" --force"; StatusMsg: "Installing VS Code Braiter extension..."; Tasks: installvscode; Flags: runhidden waituntilterminated

[Code]
function HasVSCode(): Boolean;
begin
  Result :=
    FileExists(ExpandConstant('{localappdata}\Programs\Microsoft VS Code\bin\code.cmd')) or
    FileExists(ExpandConstant('{pf}\Microsoft VS Code\bin\code.cmd')) or
    FileExists(ExpandConstant('{pf64}\Microsoft VS Code\bin\code.cmd'));
end;

function PathContainsEntry(const PathList, Entry: string): Boolean;
var
  UpperList, UpperEntry: string;
begin
  UpperList := ';' + Uppercase(PathList) + ';';
  UpperEntry := ';' + Uppercase(Entry) + ';';
  Result := Pos(UpperEntry, UpperList) > 0;
end;

procedure AddToUserPath(const Dir: string);
var
  CurPath: string;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', CurPath) then
    CurPath := '';
  if PathContainsEntry(CurPath, Dir) then
    Exit;
  if CurPath = '' then
    CurPath := Dir
  else if Copy(CurPath, Length(CurPath), 1) = ';' then
    CurPath := CurPath + Dir
  else
    CurPath := CurPath + ';' + Dir;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', CurPath);
end;

procedure RemoveFromUserPath(const Dir: string);
var
  CurPath, NewPath, Part: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', CurPath) then
    Exit;
  NewPath := '';
  while CurPath <> '' do
  begin
    P := Pos(';', CurPath);
    if P > 0 then
    begin
      Part := Copy(CurPath, 1, P - 1);
      CurPath := Copy(CurPath, P + 1, MaxInt);
    end
    else
    begin
      Part := CurPath;
      CurPath := '';
    end;
    if (Part <> '') and (CompareText(Part, Dir) <> 0) then
    begin
      if NewPath = '' then
        NewPath := Part
      else
        NewPath := NewPath + ';' + Part;
    end;
  end;
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', NewPath);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToUserPath(ExpandConstant('{app}\bin'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromUserPath(ExpandConstant('{app}\bin'));
end;
