; Cooler Windows installer (NSIS). Installs for the current user only, so it
; never asks for administrator rights.
;   makensis -DVERSION=1.0.0 -DBIN=<folder with the programs> cooler-windows.nsi

Unicode true
!include "MUI2.nsh"
!include "WinVer.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!ifndef BIN
  !define BIN "..\target\release"
!endif
!ifndef OUT
  !define OUT "CoolerWindows-Setup-${VERSION}.exe"
!endif
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\CoolerWindows"

Name "Cooler Windows"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Cooler Windows"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Cooler Windows ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Cooler Windows"
VIAddVersionKey "FileDescription" "Cooler Windows setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Cooler Windows"

!define MUI_ICON "..\assets\cooler-windows.ico"
!define MUI_UNICON "..\assets\cooler-windows.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\cooler-windows.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Cooler Windows"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Closes a running copy, wherever it was started from, so files can be
; replaced. The desktop goes first: it gives the taskbar back.
!macro CloseApp
  DetailPrint "Closing Cooler Windows if it is open..."
  nsExec::Exec 'taskkill /im cooler-windows.exe'
  Pop $0
  ${If} ${FileExists} "$INSTDIR\cooler-shell.exe"
    nsExec::Exec '"$INSTDIR\cooler-shell.exe" --stop'
    Pop $0
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\cooler-engine.exe"
    nsExec::Exec '"$INSTDIR\cooler-engine.exe" --stop'
    Pop $0
  ${EndIf}
  Sleep 500
  nsExec::Exec 'taskkill /f /im cooler-windows.exe'
  Pop $0
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Cooler Windows needs a 64-bit PC." /SD IDOK
    Abort
  ${EndIf}
  ${IfNot} ${AtLeastBuild} 26100
    MessageBox MB_ICONSTOP "Cooler Windows needs Windows 11 version 24H2 or newer." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Cooler Windows"
  !insertmacro CloseApp
  SetOutPath "$INSTDIR"
  ; New names next to the old files fail loudly if something is still open.
  SetOverwrite try
  ClearErrors
  File "${BIN}\cooler-windows.exe"
  File "${BIN}\cooler-shell.exe"
  File "${BIN}\cooler-engine.exe"
  File "${BIN}\cooler_tap.dll"
  File "..\THIRD-PARTY.md"
  ${If} ${Errors}
    MessageBox MB_ICONSTOP "Cooler Windows is still running, so it could not be updated. Quit it from the tray icon, then run setup again." /SD IDOK
    Abort "Files are in use."
  ${EndIf}

  CreateShortcut "$SMPROGRAMS\Cooler Windows.lnk" "$INSTDIR\cooler-windows.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Cooler Windows"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\cooler-windows.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /f /im cooler-windows.exe'
  Pop $0
  DetailPrint "Putting Windows back as it was..."
  nsExec::Exec '"$INSTDIR\cooler-windows.exe" --uninstall'
  Pop $0
  !insertmacro CloseApp
  ; Windows is back to normal by now, so a stuck program can simply be closed.
  nsExec::Exec 'taskkill /f /im cooler-shell.exe'
  Pop $0
  nsExec::Exec 'taskkill /f /im cooler-engine.exe'
  Pop $0
  Sleep 300
  Delete "$INSTDIR\cooler-windows.exe"
  Delete "$INSTDIR\cooler-shell.exe"
  Delete "$INSTDIR\cooler-engine.exe"
  Delete "$INSTDIR\cooler_tap.dll"
  Delete "$INSTDIR\THIRD-PARTY.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Cooler Windows.lnk"
  DeleteRegKey HKCU "${KEY}"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your templates, wallpapers and settings?" /SD IDNO IDNO keep
    RMDir /r "$APPDATA\CoolerWindows"
  keep:
SectionEnd
