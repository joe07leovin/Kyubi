; Kyubi-Setup: Kyubi as a Windows service (docs/designs/install-devops.md, section 1).
; Built by `tools/package_install.py windows`, which passes every name and folder below from
; packaging/places.toml and the release zip; nothing here names a folder of its own.
;
; Install: the program into PROGRAM, the data, settings and log folders apart from it, the first
; settings (only when none exist), the service registered (`kyubi service install`) to start
; with Windows, and the folders opened to the service's own account only. The service is
; started once a source is set up. Uninstall: the service and the program are removed; the
; data, settings and logs stay unless the person says to delete them (silent uninstall: kept).

Unicode true
!include "LogicLib.nsh"
!include "x64.nsh"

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

Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define ACCOUNT "NT SERVICE\${NAME}"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Kyubi needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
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

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "Kyubi (${PROFILE_TITLE})"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "Publisher" "Kyubi"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1

  DetailPrint "Kyubi installed. Settings: ${SETTINGS}\kyubi.toml, data: ${DATA}."
  DetailPrint "Set up a source, then start the service: sc start ${NAME}"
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
