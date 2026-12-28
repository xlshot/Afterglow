; Installs Afterglow for the person running it. No administrator rights needed.
Unicode true
!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!ifndef EXE
  !define EXE "..\Afterglow.exe"
!endif
!ifndef OUT
  !define OUT "..\Afterglow-Setup.exe"
!endif
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Afterglow"
!include "MUI2.nsh"

Name "Afterglow"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Afterglow"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Afterglow ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Afterglow"
VIAddVersionKey "FileDescription" "Afterglow Setup"
VIAddVersionKey "CompanyName" "xlshot"
VIAddVersionKey "LegalCopyright" "xlshot"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "..\assets\afterglow.ico"
!define MUI_UNICON "..\assets\afterglow.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Afterglow.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open Afterglow"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; A running program can't be written over.
!macro CloseFirst un
Function ${un}CloseFirst
  again:
    IfFileExists "$INSTDIR\Afterglow.exe" 0 done
    ClearErrors
    FileOpen $0 "$INSTDIR\Afterglow.exe" a
    IfErrors busy
    FileClose $0
    Goto done
  busy:
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "Afterglow is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY again
    Abort
  done:
FunctionEnd
!macroend
!insertmacro CloseFirst ""
!insertmacro CloseFirst "un."

Section
  Call CloseFirst
  SetOutPath "$INSTDIR"
  File "/oname=Afterglow.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Afterglow.lnk" "$INSTDIR\Afterglow.exe"
  CreateShortcut "$DESKTOP\Afterglow.lnk" "$INSTDIR\Afterglow.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Afterglow"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Afterglow.exe"
  WriteRegStr HKCU "${KEY}" "Publisher" "xlshot"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

; Settings, history and the Spotify sign-in stay in %APPDATA%\afterglow.
Section "Uninstall"
  Call un.CloseFirst
  Delete "$INSTDIR\Afterglow.exe"
  Delete "$INSTDIR\Afterglow.old"
  Delete "$INSTDIR\Afterglow.new"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ; What the hidden web player keeps for itself.
  RMDir /r "$LOCALAPPDATA\Afterglow\player"
  RMDir "$LOCALAPPDATA\Afterglow"
  Delete "$SMPROGRAMS\Afterglow.lnk"
  Delete "$DESKTOP\Afterglow.lnk"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
