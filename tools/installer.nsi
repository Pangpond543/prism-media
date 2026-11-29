; Prism Media installer (NSIS 3): one Setup.exe for Prism Player + Prism Studio (they share runtime\).
; Built by tools/release.sh:
;   makensis -DVERSION=1.1.0 -DSRC=<stage folder> -DOUT=<Setup.exe> -DICON=<icon.ico> installer.nsi
; Per-user, no admin. /S = silent install, /D=<dir> (last argument) = another folder.
; The in-app updater (zip) copies over this folder and updates DisplayVersion — keep the UNKEY name.
; A Desktop shortcut that already exists is never replaced, and the uninstaller removes only the ones made here.
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"

!define APP "Prism Media"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\PrismMedia"
!define REGKEY "Software\Prism Media\Setup"

Name "${APP}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "${REGKEY}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "${APP} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=0 "ProductName" "${APP}"
VIAddVersionKey /LANG=0 "FileDescription" "${APP} installer"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "MIT License"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\prism-player.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Prism Player"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Thai"

!macro CloseApps
  ; the files cannot be replaced while the apps are open
  nsExec::Exec 'taskkill /F /IM prism-player.exe'
  nsExec::Exec 'taskkill /F /IM prism-studio.exe'
  Sleep 800
!macroend

!macro DesktopShortcut NAME EXE
  IfFileExists "$DESKTOP\${NAME}.lnk" +3
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}"
  WriteRegDWORD HKCU "${REGKEY}" "Desktop ${NAME}" 1
!macroend

!macro RemoveDesktop NAME
  ReadRegDWORD $0 HKCU "${REGKEY}" "Desktop ${NAME}"
  IntCmp $0 1 0 +2 +2
  Delete "$DESKTOP\${NAME}.lnk"
!macroend

Section "Install"
  !insertmacro CloseApps
  SetOutPath "$INSTDIR"
  File /r "${SRC}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\${APP}"
  CreateShortcut "$SMPROGRAMS\${APP}\Prism Player.lnk" "$INSTDIR\prism-player.exe"
  CreateShortcut "$SMPROGRAMS\${APP}\Prism Studio.lnk" "$INSTDIR\prism-studio.exe"
  IfSilent shortcuts_done
  !insertmacro DesktopShortcut "Prism Player" "prism-player.exe"
  !insertmacro DesktopShortcut "Prism Studio" "prism-studio.exe"
  shortcuts_done:

  WriteRegStr HKCU "${REGKEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "Prism"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\prism-player.exe"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNKEY}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
  !insertmacro CloseApps
  ; only what this installer (or the updater) put there — the user's own files stay
  Delete "$INSTDIR\prism-player.exe"
  Delete "$INSTDIR\prism-studio.exe"
  Delete "$INSTDIR\prism.app.json"
  Delete "$INSTDIR\prism.config.json"
  Delete "$INSTDIR\LICENSE"
  RMDir /r "$INSTDIR\runtime"
  Delete "$INSTDIR\*.old"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}\Prism Player.lnk"
  Delete "$SMPROGRAMS\${APP}\Prism Studio.lnk"
  RMDir "$SMPROGRAMS\${APP}"
  !insertmacro RemoveDesktop "Prism Player"
  !insertmacro RemoveDesktop "Prism Studio"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "${REGKEY}"
SectionEnd
