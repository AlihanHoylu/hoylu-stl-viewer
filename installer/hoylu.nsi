; Per-user installer: no administrator rights needed.
; Built by scripts/build-win.sh:  makensis -DVERSION=x.y.z installer/hoylu.nsi
; Silent install, as used by `hoylu update`:  hoylu-setup.exe /S

Unicode true
!include x64.nsh

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Hoylu"
!define APP "hoylu-app.exe"
!define CLI "hoylu.exe"
!define DLL "hoylu_thumbnailer.dll"
!define PRODUCT "HoyluPP"
!define VERB_NAME "${PRODUCT} ile tablaya diz"
!define FOLDER_VERB "Software\Classes\Directory\shell\HoyluArrange"
!define BACKGROUND_VERB "Software\Classes\Directory\Background\shell\HoyluArrange"
!define PUBLISHER "Hoylu"
!define URL "https://github.com/AlihanHoylu/hoylu-stl-viewer"

Name "${PRODUCT} ${VERSION}"
OutFile "..\dist\hoylu-setup-${VERSION}.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Hoylu"
SetCompressor /SOLID lzma
Icon "..\assets\hoylu.ico"
UninstallIcon "..\assets\hoylu.ico"

LoadLanguageFile "${NSISDIR}\Contrib\Language files\Turkish.nlf"
LoadLanguageFile "${NSISDIR}\Contrib\Language files\English.nlf"

; Shown in the file's properties and by Windows security prompts.
VIProductVersion "${VERSION}.0"
VIFileVersion "${VERSION}.0"
VIAddVersionKey /LANG=${LANG_TURKISH} "ProductName" "${PRODUCT}"
VIAddVersionKey /LANG=${LANG_TURKISH} "CompanyName" "${PUBLISHER}"
VIAddVersionKey /LANG=${LANG_TURKISH} "FileDescription" "${PRODUCT} kurulumu"
VIAddVersionKey /LANG=${LANG_TURKISH} "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_TURKISH} "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=${LANG_TURKISH} "LegalCopyright" "GPL-3.0-or-later, github.com/AlihanHoylu/hoylu-stl-viewer"
VIAddVersionKey /LANG=${LANG_TURKISH} "OriginalFilename" "hoylu-setup-${VERSION}.exe"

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

; A running program or a loaded shell extension can be renamed but not
; overwritten, so the old file is moved aside first. `hoylu update` relies on
; this: it is itself running while the installer replaces it.
!macro Replace FILE
  Delete "$INSTDIR\${FILE}.old"
  Rename "$INSTDIR\${FILE}" "$INSTDIR\${FILE}.old"
  File "..\dist\${FILE}"
  Delete "$INSTDIR\${FILE}.old"
!macroend

Section
  SetRegView 64
  SetOutPath "$INSTDIR"
  !insertmacro Replace "${APP}"
  !insertmacro Replace "${CLI}"
  !insertmacro Replace "${DLL}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Left behind by 0.1.x, when the app itself was hoylu.exe.
  Delete "$INSTDIR\hoylu-cli.exe"
  DeleteRegKey HKCU "Software\Classes\Applications\hoylu.exe"
  DeleteRegKey HKCU "Software\Classes\.stl\OpenWithList\hoylu.exe"

  !insertmacro Regsvr32 '"$INSTDIR\${DLL}"'
  StrCmp $0 0 +2
    MessageBox MB_ICONEXCLAMATION "Dosya simgesi eklentisi kaydedilemedi (kod $0)." /SD IDOK

  ; `hoylu` in terminals opened from now on.
  nsExec::Exec '"$INSTDIR\${CLI}" path-add "$INSTDIR"'
  Pop $0

  ; "Open with" for .stl files.
  WriteRegStr HKCU "Software\Classes\Applications\${APP}" "FriendlyAppName" "${PRODUCT}"
  WriteRegStr HKCU "Software\Classes\Applications\${APP}\SupportedTypes" ".stl" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP}\shell\open\command" "" '"$INSTDIR\${APP}" "%1"'
  WriteRegStr HKCU "Software\Classes\.stl\OpenWithList\${APP}" "" ""

  ; Replace the old shortcuts on upgrade, keeping the install path and file associations.
  Delete "$SMPROGRAMS\Hoylu.lnk"
  Delete "$SENDTO\Hoylu ile tablaya diz.lnk"

  ; Plate layout from Explorer: "Send to" passes every selected file to one
  ; window; the folder verbs lay out all STL files in a folder.
  CreateShortcut "$SENDTO\${VERB_NAME}.lnk" "$INSTDIR\${APP}" "--arrange" "$INSTDIR\${APP}"
  WriteRegStr HKCU "${FOLDER_VERB}" "" "${VERB_NAME}"
  WriteRegStr HKCU "${FOLDER_VERB}" "Icon" "$INSTDIR\${APP}"
  WriteRegStr HKCU "${FOLDER_VERB}\command" "" '"$INSTDIR\${APP}" --arrange "%1"'
  WriteRegStr HKCU "${BACKGROUND_VERB}" "" "${VERB_NAME}"
  WriteRegStr HKCU "${BACKGROUND_VERB}" "Icon" "$INSTDIR\${APP}"
  WriteRegStr HKCU "${BACKGROUND_VERB}\command" "" '"$INSTDIR\${APP}" --arrange "%V"'

  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${APP}"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "URLInfoAbout" "${URL}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${APP}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetRegView 64
  !insertmacro Regsvr32 '/u "$INSTDIR\${DLL}"'
  nsExec::Exec '"$INSTDIR\${CLI}" path-remove "$INSTDIR"'
  Pop $0

  DeleteRegKey HKCU "Software\Classes\Applications\${APP}"
  DeleteRegKey HKCU "Software\Classes\.stl\OpenWithList\${APP}"
  DeleteRegKey HKCU "${FOLDER_VERB}"
  DeleteRegKey HKCU "${BACKGROUND_VERB}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$SENDTO\${VERB_NAME}.lnk"

  Delete "$INSTDIR\${APP}"
  Delete "$INSTDIR\${CLI}"
  Delete /REBOOTOK "$INSTDIR\${DLL}"
  Delete /REBOOTOK "$INSTDIR\${APP}.old"
  Delete /REBOOTOK "$INSTDIR\${CLI}.old"
  Delete /REBOOTOK "$INSTDIR\${DLL}.old"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /REBOOTOK "$INSTDIR"
SectionEnd
