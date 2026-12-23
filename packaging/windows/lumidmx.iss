; Installateur Windows de LumiDMX (Inno Setup 6).
; Compilé par GitHub Actions :  iscc /DAppVersion=0.1.0 /DSourceDir=<dossier de l'archive> lumidmx.iss
; - installe dans « Program Files\LumiDMX » (exécutable, icône, documentation, licence) ;
; - raccourcis menu Démarrer (et bureau en option) qui lancent LumiDMX et ouvrent l'interface ;
; - règle de pare-feu (réseau privé) pour la télécommande, la 3D sur un autre écran et Art-Net ;
; - les données de l'utilisateur (%LOCALAPPDATA%\LumiDMX) ne sont jamais supprimées.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif

[Setup]
AppId={{6F0C2B3E-8F4A-4C51-9D7E-2A1B5C9E4D30}
AppName=LumiDMX
AppVersion={#AppVersion}
AppVerName=LumiDMX {#AppVersion}
AppPublisher=sebsegard
AppPublisherURL=https://github.com/sebsegard/LumiDMX
AppSupportURL=https://github.com/sebsegard/LumiDMX
DefaultDirName={autopf}\LumiDMX
DefaultGroupName=LumiDMX
DisableProgramGroupPage=yes
LicenseFile={#SourceDir}\LICENSE
OutputDir=output
OutputBaseFilename=lumidmx-{#AppVersion}-windows-x64-setup
SetupIconFile=lumidmx.ico
UninstallDisplayIcon={app}\lumidmx.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
CloseApplications=yes

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "Créer un raccourci sur le bureau"; GroupDescription: "Raccourcis :"
Name: "firewall"; Description: "Autoriser LumiDMX sur le réseau privé (télécommande, Art-Net)"; GroupDescription: "Réseau :"

[Files]
Source: "{#SourceDir}\lumidmx.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "lumidmx.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\docs\*"; DestDir: "{app}\docs"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\LumiDMX"; Filename: "{app}\lumidmx.exe"; Parameters: "--open"; IconFilename: "{app}\lumidmx.ico"; Comment: "Console lumière DMX (ouvre l'interface dans le navigateur)"
Name: "{group}\Désinstaller LumiDMX"; Filename: "{uninstallexe}"
Name: "{autodesktop}\LumiDMX"; Filename: "{app}\lumidmx.exe"; Parameters: "--open"; IconFilename: "{app}\lumidmx.ico"; Tasks: desktopicon

[Run]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""LumiDMX"" dir=in action=allow program=""{app}\lumidmx.exe"" enable=yes profile=private,domain"; Flags: runhidden; Tasks: firewall
Filename: "{app}\lumidmx.exe"; Parameters: "--open"; Description: "Lancer LumiDMX"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""LumiDMX"""; Flags: runhidden; RunOnceId: "DelFirewall"

[Messages]
fr.FinishedLabel=LumiDMX est installé.%n%nPour l'interface USB Open DMX, installez aussi le pilote FTDI D2XX (CDM) si ce n'est pas déjà fait. Vos projets sont enregistrés dans %LOCALAPPDATA%\LumiDMX.
