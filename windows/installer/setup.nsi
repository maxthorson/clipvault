Unicode true
!include MUI2.nsh
!include x64.nsh
!include WinVer.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ClipVault"
!ifndef VERSION
  !define VERSION 0.1.0
!endif
Name "ClipVault"
OutFile "ClipVault-Setup.exe"
RequestExecutionLevel user            ; never asks for an administrator
InstallDir "$LOCALAPPDATA\Programs\ClipVault"
InstallDirRegKey HKCU "Software\ClipVault" "InstallDir"
SetCompressor /SOLID lzma
ManifestDPIAware true
ManifestSupportedOS Win10
!define MUI_ICON "clipvault.ico"
!define MUI_UNICON "clipvault.ico"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "ClipVault"
VIAddVersionKey FileDescription "ClipVault installer"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "MIT License"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\ClipVault.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastBuild} 18362
    MessageBox MB_ICONSTOP "ClipVault needs 64-bit Windows 10 (version 1903) or newer." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

; Files in use cannot be replaced or deleted. Closing the window leaves the app running near the clock.
!macro WaitForQuit
  retry:
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\ClipVault.exe"
    FileOpen $0 "$INSTDIR\ClipVault.exe" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL "ClipVault is still running. Right-click its icon near the clock and choose Quit Clipvault, then retry." /SD IDCANCEL IDRETRY retry
      SetErrorLevel 2
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section
  !insertmacro WaitForQuit
  SetOutPath $INSTDIR
  File /r "app\*"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\ClipVault.lnk" "$INSTDIR\ClipVault.exe"
  ; Once only, so an update does not bring back an icon the owner took off the desktop.
  ReadRegStr $0 HKCU "Software\ClipVault" "DesktopIcon"
  ${If} $0 == ""
    CreateShortcut "$DESKTOP\ClipVault.lnk" "$INSTDIR\ClipVault.exe"
    WriteRegStr HKCU "Software\ClipVault" "DesktopIcon" "1"
  ${EndIf}
  WriteRegStr HKCU "Software\ClipVault" "InstallDir" $INSTDIR
  WriteRegStr HKCU "${KEY}" "DisplayName" "ClipVault"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\ClipVault.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section Uninstall
  !insertmacro WaitForQuit
  ; Names what was installed instead of deleting the folder blindly. The library lives elsewhere and is kept.
  Delete "$INSTDIR\ClipVault.exe"
  Delete "$INSTDIR\clipvault-engine.exe"
  Delete "$INSTDIR\ff*.exe"
  Delete "$INSTDIR\tesseract.exe"
  Delete "$INSTDIR\av*.dll"
  Delete "$INSTDIR\sw*.dll"
  RMDir /r "$INSTDIR\tessdata"
  RMDir /r "$INSTDIR\llama-server"
  RMDir /r "$INSTDIR\whisper-cli"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\ClipVault.lnk"
  Delete "$DESKTOP\ClipVault.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\ClipVault"
SectionEnd
