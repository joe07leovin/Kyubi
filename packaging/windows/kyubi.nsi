; Kyubi-Setup: Kyubi as a Windows service (docs/designs/install-devops.md, section 1).
; Built by `tools/package_install.py windows`, which passes every name and folder below from
; packaging/places.toml and the release zip; nothing here names a folder of its own.
;
; Pages: welcome, the box's role (the one question; the choices are the install profiles this
; build carries, generated into ROLES), install, finish with "Open Kyubi" when the role serves the
; browser set-up. Silent: Kyubi-Setup.exe /S /ROLE=<role>; an unknown role exits 3 before
; anything is changed; with no /ROLE an upgrade keeps its role and a new install takes the
; unattended one. The role is written to install.toml beside kyubi.exe.
;
; Install: the program into PROGRAM, the data, settings and log folders apart from it, the first
; settings (only when none exist), the service registered (`kyubi service install`) to start
; with Windows, and the folders opened to the service's own account only. The service is
; started once a source is set up. Uninstall: the service and the program are removed; the
; data, settings and logs stay unless the person says to delete them (silent uninstall: kept).

Unicode true
!include "LogicLib.nsh"
!include "x64.nsh"
!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "FileFunc.nsh"
!include "TextFunc.nsh"
!include "WordFunc.nsh"
!include "StrFunc.nsh"

Name "Kyubi (${PROFILE_TITLE})"
OutFile "${OUTFILE}"
InstallDir "${PROGRAM}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
ShowInstDetails show
VIProductVersion "0.0.0.0"
VIAddVersionKey "ProductName" "Kyubi"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${SUMMARY}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Kyubi"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define ACCOUNT "NT SERVICE\${NAME}"

Var Role
Var Sectors
Var FirstRun
Var Browser
Var Finished
Var Answer
Var Code
Var CodeLabel
Var CopyButton
Var Adapters
Var AdapterCards
Var AdaptersFixed
!include "${ROLES}"

; Kyubi's mark, made from the logo at build time (tools/brand_images.py; package_install.py
; passes the folder): the icon, the welcome/finish side image and the page header.
!define MUI_ICON "${BRAND}\kyubi.ico"
!define MUI_UNICON "${BRAND}\kyubi.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${BRAND}\side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${BRAND}\side.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${BRAND}\header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "${BRAND}\header.bmp"
!define MUI_WELCOMEPAGE_TITLE "Install Kyubi"
!define MUI_WELCOMEPAGE_TEXT "Kyubi runs as a Windows service and starts with this PC.$\r$\n$\r$\nProgram goes to ${PROGRAM}.$\r$\nYour data goes to ${DATA} and is kept when Kyubi is removed."
!insertmacro MUI_PAGE_WELCOME
Page custom RolePage RolePageLeave
; The adapters (connectors) this box gets: ticked by role, changed later with Modify. The slot
; for the installation key page comes here in a later release (all adapters are free in 0.3).
!define MUI_PAGE_HEADER_TEXT "Adapters"
!define MUI_PAGE_HEADER_SUBTEXT "What this box connects with"
!define MUI_COMPONENTSPAGE_TEXT_TOP "Tick the adapters and site vocabularies this box needs. Run this installer again and pick Modify to add or remove adapters later."
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "Adapters:"
!define MUI_PAGE_CUSTOMFUNCTION_PRE AdaptersPre
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "Kyubi is running"
!define MUI_FINISHPAGE_TEXT "Open Kyubi to set your password, save your recovery key and set up your first site.$\r$\n$\r$\n${FIRST_RUN}"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open Kyubi"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenKyubi
!define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishShow
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function OpenKyubi
  ; Set up already: the sign-in with name and password, never the first-run page.
  ${If} $Finished == 1
    ExecShell "open" "${LOGIN}"
  ${Else}
    ExecShell "open" "${FIRST_RUN}"
  ${EndIf}
FunctionEnd

; Only a role that serves the browser set-up offers to open it.
Function FinishShow
  StrCpy $0 $Role
  Call RoleOpensBrowser
  ${If} $1 != 1
    ShowWindow $mui.FinishPage.Run ${SW_HIDE}
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Kyubi is installed as $Role. Set it up with the kyubi command (see install.md beside kyubi.exe)."
  ${ElseIf} $Finished == 1
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Already set up: sign in with your name and password."
  ${ElseIf} $Answer != 1
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Kyubi did not start. See the log in ${LOGS}, then start it with: sc start ${NAME}"
  ${ElseIf} $Code != ""
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Open Kyubi to set your password, save your recovery key and set up your first site. It asks for this one-time code:"
    ; The code large, on its own line, with a Copy button beside it.
    ${NSD_CreateLabel} 120u 105u 120u 22u "$Code"
    Pop $CodeLabel
    CreateFont $2 "Consolas" 20 700
    SendMessage $CodeLabel ${WM_SETFONT} $2 1
    SetCtlColors $CodeLabel "" transparent
    ${NSD_CreateButton} 245u 107u 50u 16u "Copy"
    Pop $CopyButton
    ${NSD_OnClick} $CopyButton CopyCode
  ${Else}
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:$FirstRun"
  ${EndIf}
FunctionEnd

; The code to the clipboard, as typed into the page (clip.exe, part of Windows).
Function CopyCode
  nsExec::Exec 'cmd.exe /d /c "echo|set /p=$Code|clip"'
  Pop $0
FunctionEnd

; A line in the install log beside the service's own log (a silent install shows no page).
Function InstallLog
  Exch $0
  ClearErrors
  FileOpen $9 "${LOGS}\install.log" a
  ${IfNot} ${Errors}
    FileSeek $9 0 END
    FileWrite $9 "$0$\r$\n"
    FileClose $9
  ${EndIf}
  DetailPrint "$0"
  Pop $0
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Kyubi needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  ; The role: /ROLE=<key>, else the role of an earlier install, else the default (the
  ; unattended one when silent). An unknown /ROLE stops here, before anything is changed.
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/ROLE=" $Role
  ${If} ${Errors}
    ReadRegStr $Role HKLM "${UNINSTALL_KEY}" "KyubiRole"
    ${If} $Role == ""
      ${If} ${Silent}
        StrCpy $Role "${ROLE_UNATTENDED}"
      ${Else}
        StrCpy $Role "${ROLE_DEFAULT}"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  StrCpy $0 $Role
  Call KnownRole
  ${If} $1 != 1
    MessageBox MB_ICONSTOP "$Role is not a role of this installer." /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
  ; The adapters: /ADAPTERS=a,b (card keys or package ids, as the catalogue names them), else those of an earlier install
  ; (Modify), else the role's (set when the role is chosen). An unknown name stops here.
  StrCpy $AdaptersFixed 0
  ClearErrors
  ${GetOptions} $R0 "/ADAPTERS=" $0
  ${IfNot} ${Errors}
    StrCpy $AdaptersFixed 1
  ${Else}
    ReadRegStr $0 HKLM "${UNINSTALL_KEY}" "KyubiAdapters"
    ${If} ${Errors}
    ${OrIf} $0 == ""
      ; An install from before 0.3 kept no list: the role's adapters, as a new install.
      StrCpy $0 ""
    ${Else}
      StrCpy $AdaptersFixed 1
    ${EndIf}
  ${EndIf}
  ${If} $AdaptersFixed == 1
    StrCpy $0 ",$0,"
    Call AdapterPick
    ${If} $1 != 0
      MessageBox MB_ICONSTOP "/ADAPTERS names $1 adapter(s) this installer does not carry." /SD IDOK
      SetErrorLevel 3
      Quit
    ${EndIf}
  ${Else}
    Call AdapterDefaults
  ${EndIf}
FunctionEnd

; Before the Adapters page: the role's adapters unless the list was given or kept.
Function AdaptersPre
  ${If} $AdaptersFixed != 1
    Call AdapterDefaults
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "-Kyubi"
  SetOutPath "$INSTDIR"
  ; An upgrade: stop and unregister the old service first; its data is not touched.
  ${If} ${FileExists} "$INSTDIR\kyubi.exe"
    nsExec::ExecToLog '"$INSTDIR\kyubi.exe" service uninstall'
    Pop $0
  ${EndIf}
  File /r "${SOURCE}\*.*"
  File "/oname=$INSTDIR\kyubi.toml.template" "${TEMPLATE}"
  File "/oname=$INSTDIR\kyubi.ico" "${BRAND}\kyubi.ico"
  ; The Start menu opens Kyubi's page in the browser, with Kyubi's mark.
  CreateShortcut "$SMPROGRAMS\Kyubi.lnk" "$WINDIR\explorer.exe" '"${LOGIN}"' "$INSTDIR\kyubi.ico" 0
  ; The role this box runs as: only its roles register when kyubi starts.
  FileOpen $9 "$INSTDIR\install.toml" w
  FileWrite $9 "# The role this box was installed as; written by the installer.$\r$\n[install]$\r$\nprofile = $\"$Role$\"$\r$\n"
  FileClose $9
  DetailPrint "Role of this box: $Role"

  CreateDirectory "${DATA}"
  CreateDirectory "${SETTINGS}"
  CreateDirectory "${LOGS}"

  ; The first settings, only when none exist. The edge id is this computer's name in lowercase
  ; letters, digits and hyphens; PowerShell does the text work.
  ${IfNot} ${FileExists} "${SETTINGS}\kyubi.toml"
    nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$id = ($$env:COMPUTERNAME.ToLowerInvariant() -replace '[^a-z0-9-]', '-').Trim('-'); if ($$id.Length -gt 64) { $$id = $$id.Substring(0, 64).Trim('-') }; if (-not $$id) { $$id = 'edge' }; $$text = [IO.File]::ReadAllText('$INSTDIR\kyubi.toml.template').Replace('{edge_id}', $$id).Replace('{data}', '${DATA}'); [IO.File]::WriteAllText('${SETTINGS}\kyubi.toml.candidate', $$text, (New-Object Text.UTF8Encoding($$false)))"`
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "Could not write the first settings (${SETTINGS}\kyubi.toml)." /SD IDOK
      Abort
    ${EndIf}
    Call SectorList
    ${If} $Sectors != ""
      System::Call 'kernel32::SetEnvironmentVariableW(w "KYUBI_SECTOR_PACKS", w "$Sectors") i.r0'
    ${EndIf}
    ReadEnvStr $0 "KYUBI_SECTOR_PACKS"
    ${If} $0 != ""
      nsExec::ExecToLog '"$WINDIR\py.exe" -3 -EsB "$INSTDIR\ontology\site_packs.py" --site "${DATA}\ontology" setup --new-config "${SETTINGS}\kyubi.toml.candidate"'
      Pop $0
      ${If} $0 != 0
        MessageBox MB_ICONSTOP "Sector pack setup failed (exit $0). Check the pack selection and system Python launcher." /SD IDOK
        Abort
      ${EndIf}
    ${EndIf}
    ClearErrors
    Rename "${SETTINGS}\kyubi.toml.candidate" "${SETTINGS}\kyubi.toml"
    IfErrors 0 +2
    Abort
  ${EndIf}

  nsExec::ExecToLog '"$INSTDIR\kyubi.exe" service install --config "${SETTINGS}\kyubi.toml" --logs "${LOGS}"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_ICONSTOP "Could not register the Kyubi service (exit $0); see the details." /SD IDOK
    Abort
  ${EndIf}

  ; Only the service's own account (and administrators) may change the data, settings and logs.
  nsExec::ExecToLog 'icacls "${DATA}" /inheritance:r /grant:r "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" "${ACCOUNT}:(OI)(CI)M"'
  Pop $0
  nsExec::ExecToLog 'icacls "${SETTINGS}" /inheritance:r /grant:r "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" "${ACCOUNT}:(OI)(CI)M"'
  Pop $1
  nsExec::ExecToLog 'icacls "${LOGS}" /inheritance:r /grant:r "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-18:(OI)(CI)F" "${ACCOUNT}:(OI)(CI)M"'
  Pop $2
  ${If} $0 != 0
  ${OrIf} $1 != 0
  ${OrIf} $2 != 0
    MessageBox MB_ICONSTOP "Could not give the service its folders; see the details." /SD IDOK
    Abort
  ${EndIf}

  ; A role with screens finishes set-up in a browser: the front door settings are written here
  ; (after the folders are closed, so they take their folder's permissions); the one-time code
  ; is made by the service itself when it starts, under its own account (see the end).
  StrCpy $FirstRun ""
  StrCpy $Browser 0
  StrCpy $0 $Role
  Call RoleOpensBrowser
  ${If} $1 == 1
    ; The service is started below either way: a box set up before (kept data) or one whose
    ; front door settings were edited still runs and is signed in to as usual.
    StrCpy $Browser 1
    nsExec::ExecToStack '"$INSTDIR\kyubi.exe" --config "${SETTINGS}\kyubi.toml" first-run prepare'
    Pop $0
    Pop $1
    ${If} $0 != 0
      DetailPrint "The browser set-up could not be prepared: $1"
    ${Else}
      ; A state made by an administrator before 0.2.1 (owner-only, unreadable by the service):
      ; it takes its folder's permissions (administrators, the system, the service's account).
      ${If} ${FileExists} "${DATA}\first-run.json"
        nsExec::ExecToLog 'icacls "${DATA}\first-run.json" /reset /Q'
        Pop $0
      ${EndIf}
      ; The code the service writes when it starts; an old one is never shown.
      Delete "${DATA}\first-run-code.txt"
    ${EndIf}
  ${EndIf}

  ; The adapters ticked (or /ADAPTERS, or kept by Modify): installed into the data folder, the
  ; other adapters that came with Kyubi unregistered unless a connection uses them. Each one's
  ; result goes to the install log; the folder then takes the data folder's permissions, so the
  ; service's own account reads it.
  Call AdapterList
  nsExec::ExecToStack '"$INSTDIR\kyubi.exe" --config "${SETTINGS}\kyubi.toml" adapters bundled --set "$Adapters"'
  Pop $0
  Pop $1
  Push "Adapters (exit $0): $1"
  Call InstallLog
  ; Any adapter not installed or removed: the install still finishes, and says so by its exit
  ; code (a silent install's caller sees it), the lines above naming which and why.
  ${If} $0 != 0
    Push "Adapters: not all were installed or removed (exit code 5)."
    Call InstallLog
    SetErrorLevel 5
  ${EndIf}
  ${If} ${FileExists} "${DATA}\adapter-packages\*.*"
    nsExec::ExecToLog 'icacls "${DATA}\adapter-packages" /reset /T /C /Q'
    Pop $0
  ${EndIf}
  ; Kept beside the program so Apps & features › Modify runs it again.
  ${If} "$EXEPATH" != "$INSTDIR\Kyubi-Setup.exe"
    CopyFiles /SILENT "$EXEPATH" "$INSTDIR\Kyubi-Setup.exe"
  ${EndIf}

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "Kyubi (${PROFILE_TITLE})"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "KyubiRole" "$Role"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "KyubiAdapters" "$AdapterCards"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "ModifyPath" '"$INSTDIR\Kyubi-Setup.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "Kyubi"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\kyubi.ico"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 0
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1

  DetailPrint "Kyubi installed. Settings: ${SETTINGS}\kyubi.toml, data: ${DATA}."
  ${If} $Browser == 1
    ; Started now, for the browser set-up: the service makes the one-time code and leaves it
    ; in the code file (administrators may read it), shown on the last page. Each try's result
    ; is in the details; a service that stops by itself (an old run still closing) is started
    ; again a few times.
    StrCpy $5 0
    ${Do}
      IntOp $5 $5 + 1
      nsExec::ExecToLog 'sc start ${NAME}'
      Pop $0
      ; 1056: already running.
      ${If} $0 == 0
      ${OrIf} $0 == 1056
        DetailPrint "Service ${NAME} start asked (try $5, exit $0)."
      ${Else}
        DetailPrint "Service ${NAME} did not start (try $5, exit $0)."
      ${EndIf}
      ; Up once its front door answers: whether the browser set-up is still to be done.
      nsExec::ExecToStack '"$INSTDIR\kyubi.exe" --config "${SETTINGS}\kyubi.toml" first-run wait --seconds ${START_WAIT}'
      Pop $0
      Pop $1
      ${If} $0 == 0
        StrCpy $Answer 1
        StrCpy $1 $1 8
        ${If} $1 == "finished"
          StrCpy $Finished 1
        ${EndIf}
        ${Break}
      ${EndIf}
      DetailPrint "Kyubi did not answer: $1"
      ${If} $5 >= 3
        ${Break}
      ${EndIf}
      Sleep 2000
    ${Loop}
    nsExec::ExecToLog 'sc query ${NAME}'
    Pop $0
    ${If} $Answer != 1
      Push "Kyubi did not start; see ${LOGS}. Start it with: sc start ${NAME}"
      Call InstallLog
    ${ElseIf} $Finished == 1
      Push "Already set up: sign in with your name and password."
      Call InstallLog
    ${Else}
      ; The code the service writes: waited for (code_wait_seconds), its "One-time code:" line
      ; read; an unreadable file or none in time is said with its path, never a blank page.
      StrCpy $2 0
      IntOp $6 ${CODE_WAIT} * 2
      ${Do}
        ClearErrors
        FileOpen $3 "${DATA}\first-run-code.txt" r
        ${IfNot} ${Errors}
          ${Do}
            ClearErrors
            FileRead $3 $4
            ${If} ${Errors}
              ${Break}
            ${EndIf}
            StrCpy $7 $4 15
            ${If} $7 == "One-time code: "
              StrCpy $Code $4 "" 15
              ${TrimNewLines} $Code $Code
            ${EndIf}
          ${Loop}
          FileClose $3
        ${EndIf}
        ${If} $Code != ""
        ${OrIf} $2 >= $6
          ${Break}
        ${EndIf}
        Sleep 500
        IntOp $2 $2 + 1
      ${Loop}
      ${If} $Code != ""
        StrCpy $FirstRun "One-time code: $Code"
        Push "Kyubi ${VERSION} installed; finish set-up at ${FIRST_RUN} with the one-time code $Code"
        Call InstallLog
      ${Else}
        StrCpy $FirstRun "No one-time code could be read from ${DATA}\first-run-code.txt within ${CODE_WAIT} s. Make a new one: kyubi first-run start (the log: ${LOGS})."
        Push "$FirstRun"
        Call InstallLog
      ${EndIf}
    ${EndIf}
  ${Else}
    DetailPrint "Set up a source, then start the service: sc start ${NAME}"
  ${EndIf}
SectionEnd

; The Adapters page's sections and helpers (AdapterDefaults, AdapterPick, AdapterList).
!include "${ADAPTERS}"

; One folder deleted whole, secrets included: the service's account holds parts of it alone
; (data\secrets), so the administrators take it over first, by their well-known SID (never a
; localised name); anything left is listed in the details and said, never skipped silently.
!macro DeleteKept FOLDER
  ${If} ${FileExists} "${FOLDER}\*.*"
    nsExec::ExecToLog 'icacls "${FOLDER}" /setowner *S-1-5-32-544 /t /c /q'
    Pop $0
    ; takeown as well, for a file icacls could not take (its /d answer is English only).
    nsExec::ExecToLog 'takeown /f "${FOLDER}" /a /r /d y'
    Pop $0
    nsExec::ExecToLog 'icacls "${FOLDER}" /grant *S-1-5-32-544:(OI)(CI)F /t /c /q'
    Pop $0
    RMDir /r "${FOLDER}"
    ${If} ${FileExists} "${FOLDER}\*.*"
      DetailPrint "Not deleted (still in ${FOLDER}):"
      nsExec::ExecToLog 'cmd.exe /d /c dir /s /b /a "${FOLDER}"'
      Pop $0
      StrCpy $R9 "$R9$\r$\n${FOLDER}"
    ${Else}
      DetailPrint "Deleted: ${FOLDER}"
    ${EndIf}
  ${EndIf}
!macroend

Section "Uninstall"
  ; Stops the service, waiting for it (bounded by service.toml), then unregisters it.
  nsExec::ExecToLog '"$INSTDIR\kyubi.exe" service uninstall'
  Pop $0
  ${If} $0 != 0
    nsExec::ExecToLog 'sc stop ${NAME}'
    Pop $0
    Sleep 3000
  ${EndIf}
  SetShellVarContext all
  Delete "$SMPROGRAMS\Kyubi.lnk"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL_KEY}"
  ; The sealed log is kept unless the person says otherwise; a silent uninstall keeps it unless
  ; it is given /DELETEDATA (a test box reset).
  ${un.GetParameters} $R0
  ClearErrors
  ${un.GetOptions} $R0 "/DELETEDATA" $R1
  ${IfNot} ${Errors}
    Goto delete
  ${EndIf}
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
    "Also delete Kyubi's data, settings and logs?$\r$\n$\r$\n${DATA}$\r$\n${SETTINGS}$\r$\n${LOGS}$\r$\n$\r$\nThe sealed log cannot be recovered afterwards." \
    /SD IDNO IDYES delete
  DetailPrint "Kept: ${DATA}, ${SETTINGS}, ${LOGS}."
  Goto done
  delete:
    StrCpy $R9 ""
    !insertmacro DeleteKept "${DATA}"
    !insertmacro DeleteKept "${SETTINGS}"
    !insertmacro DeleteKept "${LOGS}"
    ; Their common folder (C:\ProgramData\Kyubi), once empty.
    RMDir "$APPDATA\Kyubi"
    ${If} $R9 != ""
      MessageBox MB_ICONEXCLAMATION "Some files could not be deleted (listed in the details):$R9" /SD IDOK
      SetErrorLevel 4
    ${EndIf}
  done:
SectionEnd
