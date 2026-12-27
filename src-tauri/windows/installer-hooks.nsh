!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh

; Runs before everything else, because sections run in the order they are declared. Says why the app
; can't work on this PC, instead of failing later.
Section "-Check Windows"
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP|MB_OK "Open Tool Shed needs a 64-bit version of Windows 10 or 11." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
SectionEnd

; An assistant that is open keeps ots.exe running, and Windows can't replace or delete a running file.
; ots.exe ends its own other copies. The assistant itself keeps running.
!macro NSIS_HOOK_PREINSTALL
  ${If} ${FileExists} "$INSTDIR\ots.exe"
    nsExec::Exec '"$INSTDIR\ots.exe" --stop-others'
  ${EndIf}
!macroend

; Take the app out of assistants and the terminal again. During an update the uninstaller runs too, but
; then in its own folder instead of from a temporary copy, and everything has to stay set up.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$INSTDIR\ots.exe" --stop-others'
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    nsExec::Exec '"$INSTDIR\ots.exe" agents remove all'
    nsExec::Exec '"$INSTDIR\ots.exe" path remove'
    nsExec::Exec '"$INSTDIR\ots.exe" menu remove'
  ${EndIf}
!macroend
