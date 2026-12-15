; Per-user installer: no administrator rights needed.
; Built by scripts/build-win.sh:  makensis -DVERSION=x.y.z installer/hoylu.nsi

Unicode true
!include x64.nsh

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Hoylu"
!define DLL "hoylu_thumbnailer.dll"

Name "Hoylu ${VERSION}"
OutFile "..\dist\hoylu-setup-${VERSION}.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Hoylu"
SetCompressor /SOLID lzma

LoadLanguageFile "${NSISDIR}\Contrib\Language files\Turkish.nlf"
LoadLanguageFile "${NSISDIR}\Contrib\Language files\English.nlf"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

; regsvr32 must be the 64-bit one so the handler lands in the 64-bit registry view.
!macro Regsvr32 ARGS
  ${DisableX64FSRedirection}
  ExecWait '"$SYSDIR\regsvr32.exe" /s ${ARGS}' $0
  ${EnableX64FSRedirection}
!macroend

Section
  SetRegView 64
  SetOutPath "$INSTDIR"

  ; The shell may still have the old handler loaded; a loaded DLL can be
  ; renamed but not overwritten.
  Delete "$INSTDIR\${DLL}.old"
  Rename "$INSTDIR\${DLL}" "$INSTDIR\${DLL}.old"
  Delete /REBOOTOK "$INSTDIR\${DLL}.old"

  File "..\dist\hoylu.exe"
  File "..\dist\hoylu-cli.exe"
  File "..\dist\${DLL}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  !insertmacro Regsvr32 '"$INSTDIR\${DLL}"'
  StrCmp $0 0 +2
    MessageBox MB_ICONEXCLAMATION "Dosya simgesi eklentisi kaydedilemedi (kod $0)." /SD IDOK

  ; "Open with" entry for .stl files.
  WriteRegStr HKCU "Software\Classes\Applications\hoylu.exe" "FriendlyAppName" "Hoylu"
  WriteRegStr HKCU "Software\Classes\Applications\hoylu.exe\SupportedTypes" ".stl" ""
  WriteRegStr HKCU "Software\Classes\Applications\hoylu.exe\shell\open\command" "" '"$INSTDIR\hoylu.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.stl\OpenWithList\hoylu.exe" "" ""

  CreateShortcut "$SMPROGRAMS\Hoylu.lnk" "$INSTDIR\hoylu.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Hoylu"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\hoylu.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetRegView 64
  !insertmacro Regsvr32 '/u "$INSTDIR\${DLL}"'

  DeleteRegKey HKCU "Software\Classes\Applications\hoylu.exe"
  DeleteRegKey HKCU "Software\Classes\.stl\OpenWithList\hoylu.exe"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  Delete "$SMPROGRAMS\Hoylu.lnk"

  Delete "$INSTDIR\hoylu.exe"
  Delete "$INSTDIR\hoylu-cli.exe"
  Delete /REBOOTOK "$INSTDIR\${DLL}"
  Delete /REBOOTOK "$INSTDIR\${DLL}.old"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"
SectionEnd
