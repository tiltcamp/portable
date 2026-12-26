; Removing the app also removes the background service. Memories are kept.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    nsExec::Exec '"$INSTDIR\portable.exe" uninstall'
    Pop $0
  ${EndIf}
!macroend
