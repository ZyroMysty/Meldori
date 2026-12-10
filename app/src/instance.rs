//! Nur eine Meldori-Instanz: Ein zweiter Start (z. B. Doppelklick auf eine .meld- oder
//! .meldpack-Datei) gibt seine Dateien an das laufende Fenster weiter und beendet sich.

use std::path::{Path, PathBuf};

/// Datei, über die ein zweiter Start dem laufenden Fenster Dateien übergibt.
pub fn handoff_file(data: &Path) -> PathBuf {
    data.join("open-request.json")
}

/// `true`, wenn schon eine Instanz läuft (dann wurden die Dateien übergeben und das Fenster geweckt).
pub fn already_running(identifier: &str, data: &Path, files: &[PathBuf]) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = format!("Local\\{identifier}.instance")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: gültiger, nullterminierter Name; der Griff bleibt bis zum Prozessende offen
    let exists = unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !h.is_null() && GetLastError() == ERROR_ALREADY_EXISTS
    };
    if !exists {
        return false;
    }
    if !files.is_empty() {
        let list: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
        let _ = std::fs::write(
            handoff_file(data),
            serde_json::to_vec(&list).unwrap_or_default(),
        );
    }
    focus_window("Meldori");
    true
}

/// Fenster mit diesem Titel nach vorne holen.
pub fn focus_window(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let t: Vec<u16> = title.encode_utf16().chain([0]).collect();
    // SAFETY: Titel ist nullterminiert; ein fehlendes Fenster ergibt einen Null-Griff
    unsafe {
        let h = FindWindowW(std::ptr::null(), t.as_ptr());
        if !h.is_null() {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

/// Vom zweiten Start übergebene Dateien abholen (und die Übergabe löschen).
pub fn take_handoff(data: &Path) -> Vec<PathBuf> {
    let f = handoff_file(data);
    let Ok(raw) = std::fs::read(&f) else {
        return vec![];
    };
    let _ = std::fs::remove_file(&f);
    serde_json::from_slice::<Vec<String>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .collect()
}
