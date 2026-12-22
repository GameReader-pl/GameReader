; Hooks for Tauri's NSIS installer template (`bundle.windows.nsis.installerHooks`).

; A hooked game keeps the hook runtime loaded until it exits, even after
; GameReader closed, and a loaded DLL cannot be overwritten. It can be renamed,
; so move it aside and let the installer write the new one. The old copy goes
; away now, or on the next restart if a game still holds it.
!macro GR_RELEASE_HOOK_RUNTIME FILENAME
  ${If} ${FileExists} "$INSTDIR\hook\runtime\${FILENAME}"
    Push $R0
    GetTempFileName $R0 "$INSTDIR\hook\runtime"
    Delete $R0 ; `Rename` needs a free name
    Rename "$INSTDIR\hook\runtime\${FILENAME}" $R0
    Delete /REBOOTOK $R0
    ; The leftover is harmless: do not ask the user to restart for it.
    SetRebootFlag false
    Pop $R0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; The template asks to close a running app only after this hook, and Cancel
  ; there would leave the installed version without its runtime. Ask first.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro GR_RELEASE_HOOK_RUNTIME "gr_hook_runtime_x64.dll"
  !insertmacro GR_RELEASE_HOOK_RUNTIME "gr_hook_runtime_x86.dll"
!macroend
