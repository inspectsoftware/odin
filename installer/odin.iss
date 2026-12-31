#ifndef Version
  #error Build the installer with: cargo xtask installer
#endif

#define Program "odin.exe"
#define Repository "https://github.com/inspectsoftware/odin"

[Setup]
AppId={{CD5E086D-8E60-4932-8C27-EE2D7556034E}
AppName=Odin
AppVersion={#Version}
AppVerName=Odin {#Version}
AppPublisher=Atoma Labs
AppPublisherURL=https://atomalabs.org
AppSupportURL={#Repository}/issues
AppUpdatesURL={#Repository}/releases
VersionInfoVersion={#Version}
DefaultDirName={autopf}\Odin
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
SetupIconFile=..\crates\odin-app\assets\odin.ico
WizardImageFile=side.png
WizardSmallImageFile=small.png
UninstallDisplayIcon={app}\{#Program}
UninstallDisplayName=Odin
OutputBaseFilename=Odin-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter={#Program}
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "zh"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"

[CustomMessages]
en.ForgetData=Also delete your Odin data: bookmarks, history, saved tabs, cookies and settings?%n%nThis cannot be undone.
ru.ForgetData=Удалить также ваши данные Odin: закладки, историю, сохранённые вкладки, файлы cookie и настройки?%n%nЭто нельзя отменить.
uk.ForgetData=Видалити також ваші дані Odin: закладки, історію, збережені вкладки, файли cookie та налаштування?%n%nЦе не можна скасувати.
de.ForgetData=Auch Ihre Odin-Daten löschen: Lesezeichen, Verlauf, gespeicherte Tabs, Cookies und Einstellungen?%n%nDas kann nicht rückgängig gemacht werden.
es.ForgetData=¿Eliminar también sus datos de Odin: marcadores, historial, pestañas guardadas, cookies y ajustes?%n%nEsta acción no se puede deshacer.
fr.ForgetData=Supprimer aussi vos données Odin : favoris, historique, onglets enregistrés, cookies et paramètres ?%n%nCette action est irréversible.
pl.ForgetData=Usunąć także dane Odina: zakładki, historię, zapisane karty, pliki cookie i ustawienia?%n%nTej operacji nie można cofnąć.
it.ForgetData=Eliminare anche i dati di Odin: segnalibri, cronologia, schede salvate, cookie e impostazioni?%n%nL'operazione non può essere annullata.
pt.ForgetData=Excluir também seus dados do Odin: favoritos, histórico, abas salvas, cookies e configurações?%n%nIsso não pode ser desfeito.
tr.ForgetData=Odin verileriniz de silinsin mi: yer imleri, geçmiş, kayıtlı sekmeler, çerezler ve ayarlar?%n%nBu işlem geri alınamaz.
zh.ForgetData=是否同时删除您的 Odin 数据：书签、历史记录、保存的标签页、Cookie 和设置？%n%n此操作无法撤销。
ja.ForgetData=ブックマーク、履歴、保存したタブ、Cookie、設定などの Odin のデータも削除しますか？%n%nこの操作は取り消せません。
ko.ForgetData=북마크, 기록, 저장된 탭, 쿠키, 설정 등 Odin 데이터도 삭제할까요?%n%n이 작업은 취소할 수 없습니다.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
Type: filesandordirs; Name: "{app}\fallback"

[Files]
Source: "{#Build}\{#Program}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Build}\libEGL.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Build}\libGLESv2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Runtime}\msvcp140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Runtime}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Runtime}\vcruntime140_1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Build}\fallback\*"; DestDir: "{app}\fallback"; Excludes: "\include,\cmake,\libcef_dll,\CMakeLists.txt,\archive.json,\bootstrap.exe,\bootstrapc.exe,*.lib,*.pdb"; Flags: ignoreversion recursesubdirs
Source: "{#Build}\licences.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\crates\odin-app\assets\LICENSE-lucide.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Odin"; Filename: "{app}\{#Program}"
Name: "{autodesktop}\Odin"; Filename: "{app}\{#Program}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#Program}"; Description: "{cm:LaunchProgram,Odin}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#Program}"; Parameters: "--forget-containers"; RunOnceId: "ForgetContainers"; Flags: runhidden waituntilterminated

[Code]
function IsRunning(const Name: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(ExpandConstant('{app}\') + Name) then
    try
      Stream := TFileStream.Create(ExpandConstant('{app}\') + Name, fmOpenReadWrite);
      Stream.Free;
    except
      Result := True;
    end;
end;

function ChromiumStays(): Boolean;
var
  Tries: Integer;
begin
  Result := True;
  for Tries := 1 to 60 do begin
    Result := IsRunning('fallback\odin-fallback.exe') or IsRunning('fallback\libcef.dll');
    if not Result then
      Exit;
    Sleep(250);
  end;
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  while Result and (IsRunning('{#Program}') or ChromiumStays()) do
    Result := SuppressibleMsgBox(FmtMessage(SetupMessage(msgUninstallAppRunningError), ['Odin']), mbError, MB_OKCANCEL, IDCANCEL) = IDOK;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Data: String;
begin
  Data := ExpandConstant('{localappdata}\Odin');
  if (Step = usPostUninstall) and DirExists(Data) then
    if SuppressibleMsgBox(CustomMessage('ForgetData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(Data, True, True, True);
end;
