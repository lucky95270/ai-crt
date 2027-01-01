; AI CRT Windows installer (NSIS 3.x, per-user install, no admin required).
; Build from a staging directory containing ai-crt.exe, AI CRT.exe,
; ironrdp-agent.exe, web/, LICENSE, README.md and the .cmd launchers:
;   makensis /DVERSION=0.2.1 /DOUTFILE=dist\ai-crt-v0.2.1-windows-x86_64-setup.exe ai-crt.nsi
Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.2.1"
!endif
!ifndef OUTFILE
  !define OUTFILE "ai-crt-v${VERSION}-windows-x86_64-setup.exe"
!endif

!define APPNAME "AI CRT"

Name "${APPNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\AI CRT"
InstallDirRegKey HKCU "Software\AICRT" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

Section "AI CRT" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "ai-crt.exe"
  File "AI CRT.exe"
  File "ironrdp-agent.exe"
  File "LICENSE"
  File "README.md"
  File "ai-crt-desktop.cmd"
  File "ai-crt-serve.cmd"
  SetOutPath "$INSTDIR\web"
  File /r "web\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\AI CRT"
  CreateShortcut "$SMPROGRAMS\AI CRT\AI CRT.lnk" "$INSTDIR\AI CRT.exe" "" "$INSTDIR\AI CRT.exe" 0
  CreateShortcut "$SMPROGRAMS\AI CRT\AI CRT (Web desktop).lnk" "$INSTDIR\ai-crt.exe" "desktop" "$INSTDIR\ai-crt.exe" 0
  CreateShortcut "$SMPROGRAMS\AI CRT\Uninstall AI CRT.lnk" "$INSTDIR\uninstall.exe"
  CreateShortcut "$DESKTOP\AI CRT.lnk" "$INSTDIR\AI CRT.exe" "" "$INSTDIR\AI CRT.exe" 0

  WriteRegStr HKCU "Software\AICRT" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\AICRT" "Version" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "DisplayName" "AI CRT ${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "Publisher" "ai-crt"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "DisplayIcon" "$INSTDIR\AI CRT.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\ai-crt.exe"
  Delete "$INSTDIR\AI CRT.exe"
  Delete "$INSTDIR\ironrdp-agent.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\ai-crt-desktop.cmd"
  Delete "$INSTDIR\ai-crt-serve.cmd"
  RMDir /r "$INSTDIR\web"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\AI CRT\AI CRT.lnk"
  Delete "$SMPROGRAMS\AI CRT\AI CRT (Web desktop).lnk"
  Delete "$SMPROGRAMS\AI CRT\Uninstall AI CRT.lnk"
  RMDir "$SMPROGRAMS\AI CRT"
  Delete "$DESKTOP\AI CRT.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AICRT"
  DeleteRegKey HKCU "Software\AICRT"
SectionEnd
