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
Var FirstRun
!include "${ROLES}"

!define MUI_WELCOMEPAGE_TITLE "Install Kyubi"
!define MUI_WELCOMEPAGE_TEXT "Kyubi runs as a Windows service and starts with this PC.$\r$\n$\r$\nProgram goes to ${PROGRAM}.$\r$\nYour data goes to ${DATA} and is kept when Kyubi is removed."
!insertmacro MUI_PAGE_WELCOME
Page custom RolePage RolePageLeave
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
  ExecShell "open" "${FIRST_RUN}"
FunctionEnd

; Only a role that serves the browser set-up offers to open it.
Function FinishShow
  StrCpy $0 $Role
  Call RoleOpensBrowser
  ${If} $1 != 1
    ShowWindow $mui.FinishPage.Run ${SW_HIDE}
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Kyubi is installed as $Role. Set it up with the kyubi command (see install.md beside kyubi.exe)."
  ${ElseIf} $FirstRun != ""
    SendMessage $mui.FinishPage.Text ${WM_SETTEXT} 0 "STR:Open Kyubi to set your password, save your recovery key and set up your first site.$\r$\n$\r$\n$FirstRun"
  ${EndIf}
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
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "Kyubi"
  SetOutPath "$INSTDIR"
  ; An upgrade: stop and unregister the old service first; its data is not touched.
  ${If} ${FileExists} "$INSTDIR\kyubi.exe"
    nsExec::ExecToLog '"$INSTDIR\kyubi.exe" service uninstall'
    Pop $0
  ${EndIf}
  File /r "${SOURCE}\*.*"
  File "/oname=$INSTDIR\kyubi.toml.template" "${TEMPLATE}"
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
    nsExec::ExecToLog `powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "$$id = ($$env:COMPUTERNAME.ToLowerInvariant() -replace '[^a-z0-9-]', '-').Trim('-'); if ($$id.Length -gt 64) { $$id = $$id.Substring(0, 64).Trim('-') }; if (-not $$id) { $$id = 'edge' }; $$text = [IO.File]::ReadAllText('$INSTDIR\kyubi.toml.template').Replace('{edge_id}', $$id).Replace('{data}', '${DATA}'); [IO.File]::WriteAllText('${SETTINGS}\kyubi.toml', $$text, (New-Object Text.UTF8Encoding($$false)))"`
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONSTOP "Could not write the first settings (${SETTINGS}\kyubi.toml)." /SD IDOK
      Abort
    ${EndIf}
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

  ; A role with screens finishes set-up in a browser: the front door and a one-time code, made
  ; after the folders are closed (its files inherit that) and before the service starts (a fresh box serves only the front door until a source is set
  ; up). An upgrade or a box already set up makes no new code.
  StrCpy $FirstRun ""
  StrCpy $0 $Role
  Call RoleOpensBrowser
  ${If} $1 == 1
  ${AndIfNot} ${FileExists} "${DATA}\first-run.json"
    nsExec::ExecToStack '"$INSTDIR\kyubi.exe" --config "${SETTINGS}\kyubi.toml" first-run start'
    Pop $0
    Pop $FirstRun
    ${If} $0 != 0
      DetailPrint "The browser set-up could not be prepared: $FirstRun"
      StrCpy $FirstRun ""
    ${Else}
      DetailPrint "$FirstRun"
    ${EndIf}
  ${EndIf}

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "Kyubi (${PROFILE_TITLE})"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "KyubiRole" "$Role"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "Kyubi"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1

  DetailPrint "Kyubi installed. Settings: ${SETTINGS}\kyubi.toml, data: ${DATA}."
  ${If} $FirstRun != ""
    ; Started now, for the browser set-up.
    nsExec::ExecToLog 'sc start ${NAME}'
    Pop $0
  ${Else}
    DetailPrint "Set up a source, then start the service: sc start ${NAME}"
  ${EndIf}
SectionEnd

Section "Uninstall"
  nsExec::ExecToLog '"$INSTDIR\kyubi.exe" service uninstall'
  Pop $0
  RMDir /r "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL_KEY}"
  ; The sealed log is kept unless the person says otherwise; a silent uninstall keeps it.
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
    "Also delete Kyubi's data, settings and logs?$\r$\n$\r$\n${DATA}$\r$\n${SETTINGS}$\r$\n${LOGS}$\r$\n$\r$\nThe sealed log cannot be recovered afterwards." \
    /SD IDNO IDYES delete
  DetailPrint "Kept: ${DATA}, ${SETTINGS}, ${LOGS}."
  Goto done
  delete:
    RMDir /r "${DATA}"
    RMDir /r "${SETTINGS}"
    RMDir /r "${LOGS}"
  done:
SectionEnd
