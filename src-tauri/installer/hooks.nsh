; Ergänzungen zum Tauri-NSIS-Installer.

!macro MELDORI_REMOVE_ASSOC EXT CLASS
  ; Nur entfernen, wenn die Endung noch zu Meldori gehört (fremde Zuordnungen bleiben).
  ReadRegStr $0 HKCU "Software\Classes\${EXT}" ""
  StrCmp $0 "${CLASS}" 0 +3
    DeleteRegKey HKCU "Software\Classes\${EXT}"
    DeleteRegKey HKCU "Software\Classes\${CLASS}"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri merkt sich bei jeder Installation über eine bestehende (Update) die eigene Zuordnung
  ; als „vorherige“ und stellt sie beim Deinstallieren wieder her → Endung zeigt ins Leere.
  ; Bei einem Update läuft danach sofort die Installation und legt die Zuordnung neu an.
  !insertmacro MELDORI_REMOVE_ASSOC ".meld" "Meldori-Projekt"
  !insertmacro MELDORI_REMOVE_ASSOC ".meldpack" "Meldori-Plugin"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
