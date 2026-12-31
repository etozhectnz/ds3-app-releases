; Drivers are installed and removed together with the app, under the same
; administrator request. ds3-setup shows its own errors and warnings, except
; in a silent installation, where a window would wait for nobody.

!macro DS3_DRIVERS action
  ${If} ${Silent}
    nsExec::Exec '"$INSTDIR\ds3-setup.exe" ${action} --yes'
  ${Else}
    nsExec::Exec '"$INSTDIR\ds3-setup.exe" ${action} --window'
  ${EndIf}
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Ставлю драйверы геймпада, это может занять минуту..."
  !insertmacro DS3_DRIVERS "install"
  ${If} $0 == 3010
    SetRebootFlag true
  ${ElseIf} $0 != 0
    DetailPrint "Драйверы не установлены. Запустите установщик ещё раз."
    SetErrorLevel 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; An update keeps the drivers.
  ${If} $UpdateMode <> 1
    !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    DetailPrint "Возвращаю прежний драйвер геймпада, это может занять минуту..."
    !insertmacro DS3_DRIVERS "uninstall"
    ${If} $0 == 3010
      SetRebootFlag true
    ${ElseIf} $0 != 0
      ; Without ds3-setup the drivers could no longer be removed.
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Драйверы удалить не удалось. Всё равно удалить программу?" /SD IDNO IDYES +2
      Abort
    ${EndIf}
  ${EndIf}
!macroend

; Inserted among the pages, where the variables of the reinstall page exist.
!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_CUSTOMFUNCTION_GUIINIT Ds3KeepDrivers

  ; For an update the page offers to uninstall first, which would also remove
  ; the drivers. The other answer is the right default here.
  Function Ds3KeepDrivers
    Push $0
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ${If} $0 != ""
    ${AndIf} $0 != "${VERSION}"
      StrCpy $ReinstallPageCheck 2
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend
