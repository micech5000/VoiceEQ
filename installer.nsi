Unicode true
RequestExecutionLevel user
Name "VoiceEQ"
OutFile "dist/VoiceEQ-Setup-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\VoiceEQ"
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "x64.nsh"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\VoiceEQ.exe"
!define MUI_FINISHPAGE_LINK "Скачать драйвер VB-CABLE для виртуального микрофона"
!define MUI_FINISHPAGE_LINK_LOCATION "https://vb-audio.com/Cable/"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "Для VoiceEQ требуется 64-разрядная Windows."
    Abort
  ${EndIf}
FunctionEnd

Section "VoiceEQ"
  SetOutPath "$INSTDIR"
  File "dist/VoiceEQ.exe"
  File "README.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\VoiceEQ.lnk" "$INSTDIR\VoiceEQ.exe"
  CreateShortcut "$DESKTOP\VoiceEQ.lnk" "$INSTDIR\VoiceEQ.exe"
  !define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\VoiceEQ"
  WriteRegStr HKCU "${KEY}" "DisplayName" "VoiceEQ"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "0.2.0"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\VoiceEQ.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\VoiceEQ.lnk"
  Delete "$DESKTOP\VoiceEQ.lnk"
  Delete "$INSTDIR\VoiceEQ.exe"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
