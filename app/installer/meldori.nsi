; Meldori-Installationsprogramm (nativ, ohne WebView).
; Ersetzt eine 1.x-Installation (Tauri) an derselben Stelle: gleicher Ordner, gleicher
; Deinstallations-Eintrag, gleiche Verknüpfungen und Dateizuordnungen.
;
; Erwartet beim Bauen: /DVERSION=2.0.0 /DPRODUCT="Meldori" /DSRC=<Ordner mit allen Dateien>
;                      /DOUT=<Installer.exe> /DICON=<icon.ico>
; Aufruf: /S = still; /UPDATE = nach der Installation Meldori neu starten.

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define EXE "Meldori.exe"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT}"
!define MANUKEY "Software\Meldori\${PRODUCT}"

Name "${PRODUCT}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\${PRODUCT}"
InstallDirRegKey HKCU "${MANUKEY}" ""
BrandingText "${PRODUCT} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${PRODUCT} Setup"
VIAddVersionKey "CompanyName" "Meldori"
VIAddVersionKey "LegalCopyright" "© 2026 Meldori"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "English"

LangString RUNNING ${LANG_GERMAN} "Meldori läuft noch. Bitte schließen und auf OK klicken."
LangString RUNNING ${LANG_ENGLISH} "Meldori is still running. Please close it and click OK."

; Wartet, bis eine Datei ersetzt werden kann (Meldori beendet sich beim Update selbst).
!macro WAIT_UNLOCKED FILE
  StrCpy $1 0
  ${Do}
    ClearErrors
    ${IfNot} ${FileExists} "${FILE}"
      ${Break}
    ${EndIf}
    FileOpen $0 "${FILE}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    IntOp $1 $1 + 1
    ${If} $1 > 40
      IfSilent +2
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(RUNNING)" IDOK +2
      Abort
      StrCpy $1 0
    ${EndIf}
    Sleep 250
  ${Loop}
!macroend

!macro ASSOC EXT CLASS DESC
  WriteRegStr HKCU "Software\Classes\${EXT}" "" "${CLASS}"
  WriteRegStr HKCU "Software\Classes\${CLASS}" "" "${DESC}"
  WriteRegStr HKCU "Software\Classes\${CLASS}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
!macroend

!macro UNASSOC EXT CLASS
  ; Nur entfernen, wenn die Endung noch zu Meldori gehört (fremde Zuordnungen bleiben).
  ReadRegStr $0 HKCU "Software\Classes\${EXT}" ""
  StrCmp $0 "${CLASS}" 0 +3
    DeleteRegKey HKCU "Software\Classes\${EXT}"
    DeleteRegKey HKCU "Software\Classes\${CLASS}"
!macroend

Section "Meldori"
  SetOutPath "$INSTDIR"
  !insertmacro WAIT_UNLOCKED "$INSTDIR\${EXE}"
  !insertmacro WAIT_UNLOCKED "$INSTDIR\editor-app.exe"

  ; Reste der WebView-Version (1.x) entfernen
  Delete "$INSTDIR\editor-app.exe"
  Delete "$INSTDIR\MicrosoftEdgeWebview2Setup.exe"
  ; Mitgelieferte Plugins vollständig ersetzen (entfernte sollen nicht liegen bleiben)
  RMDir /r "$INSTDIR\plugins-builtin"

  File /r "${SRC}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Verknüpfungen (überschreiben die alten, die auf editor-app.exe zeigten)
  CreateShortCut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${EXE}"
  ${If} ${FileExists} "$DESKTOP\${PRODUCT}.lnk"
    CreateShortCut "$DESKTOP\${PRODUCT}.lnk" "$INSTDIR\${EXE}"
  ${EndIf}

  !insertmacro ASSOC ".meld" "Meldori-Projekt" "Meldori Projekt"
  !insertmacro ASSOC ".meldpack" "Meldori-Plugin" "Meldori Plugin-Paket"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  WriteRegStr HKCU "${MANUKEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "Meldori"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"

  ; Nach einem Update gleich wieder starten
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  !insertmacro WAIT_UNLOCKED "$INSTDIR\${EXE}"
  RMDir /r "$INSTDIR"
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$DESKTOP\${PRODUCT}.lnk"
  !insertmacro UNASSOC ".meld" "Meldori-Projekt"
  !insertmacro UNASSOC ".meldpack" "Meldori-Plugin"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  DeleteRegKey HKCU "${UNINSTKEY}"
  DeleteRegKey HKCU "${MANUKEY}"
  ; Einstellungen, Plugins und Wiederherstellung (%APPDATA%) bleiben erhalten
SectionEnd
