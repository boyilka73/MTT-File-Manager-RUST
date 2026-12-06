//! Windows shell integration: single-instance IPC, `HKCU` registration and the
//! `DialogCompanion` overlay.
//!
//! Boundary: this crate owns everything that talks to Windows shell surfaces
//! and must not depend on `eframe`/`egui` or on the VFS. The host polls it for
//! incoming paths and decides which tab to open. Full implementation lands in
//! Этап 7; the wire format is pinned here so the host and the IPC server cannot
//! drift apart.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;

/// Named pipe used by every secondary launch.
pub const PIPE_NAME: &str = r"\\.\pipe\mtt_file_manager_ipc";

/// CLSID that Explorer's `Win + E` delegates to (`opennewwindow`).
pub const EXPLORER_FOLDER_CLSID: &str = "{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";

/// `HKCU` keys touched by the optional registration.
pub const HKCU_FOLDER_COMMAND_KEY: &str = r"Software\Classes\Folder\shell\open\command";
pub const HKCU_OPENNEWWINDOW_KEY: &str =
    r"Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command";

/// Window class of the shell's open/save dialogs.
pub const DIALOG_WINDOW_CLASS: &str = "#32770";

/// One command a secondary instance sends to the running one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcRequest {
    /// Open a path in a new tab of the active window.
    OpenPath(String),
    /// Ask the running instance to surface its window.
    Activate,
}

impl IpcRequest {
    /// Encodes a request as a single newline-terminated UTF-8 line.
    ///
    /// Paths never contain a newline on Windows, so the newline is a safe
    /// terminator and keeps the protocol trivially debuggable by hand.
    pub fn encode(&self) -> String {
        match self {
            Self::OpenPath(path) => format!("open\t{path}\n"),
            Self::Activate => "activate\n".to_string(),
        }
    }

    /// Decodes one line produced by [`IpcRequest::encode`].
    pub fn decode(line: &str) -> Result<Self, ShellError> {
        let line = line.trim_end_matches(['\r', '\n']);
        match line.split_once('\t') {
            Some(("open", path)) if !path.is_empty() => Ok(Self::OpenPath(path.to_string())),
            Some(("open", _)) => Err(ShellError::MalformedRequest(line.to_string())),
            Some(_) => Err(ShellError::MalformedRequest(line.to_string())),
            None if line == "activate" => Ok(Self::Activate),
            None => Err(ShellError::MalformedRequest(line.to_string())),
        }
    }
}

/// A foreground window that looks like a shell file dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogCandidate {
    pub hwnd: isize,
    /// `true` when the dialog already has a typed path we can replace.
    pub has_edit_control: bool,
}

/// Reads the window class of `hwnd` (`"#32770"` for a shell dialog).
///
/// This is the cheap pre-filter of the `DialogCompanion` overlay: only windows
/// whose class matches [`DIALOG_WINDOW_CLASS`] are worth the far more expensive
/// UI Automation enumeration. Implemented here rather than in the host so the
/// `windows` crate stays confined to this crate's boundary.
pub fn window_class_name(hwnd: isize) -> Result<String, ShellError> {
    if hwnd == 0 {
        return Err(ShellError::AutomationUnavailable { hwnd });
    }
    let mut buffer = [0u16; 256];
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    // SAFETY: `buffer` is a live, correctly sized UTF-16 buffer and the handle
    // is only read by the OS; an invalid handle simply returns 0.
    let written = unsafe { GetClassNameW(handle, &mut buffer) };
    if written <= 0 {
        return Err(ShellError::AutomationUnavailable { hwnd });
    }
    let len = (written as usize).min(buffer.len());
    Ok(String::from_utf16_lossy(&buffer[..len]))
}

/// `true` when the window is a shell open/save dialog, i.e. a `DialogCompanion`
/// target.
pub fn is_shell_dialog(hwnd: isize) -> bool {
    window_class_name(hwnd).is_ok_and(|class| class == DIALOG_WINDOW_CLASS)
}

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("malformed IPC request: {0}")]
    MalformedRequest(String),
    #[error("named pipe {pipe} failed: {reason}")]
    Pipe { pipe: &'static str, reason: String },
    #[error("registry operation failed for {key}: {reason}")]
    Registry { key: &'static str, reason: String },
    #[error("UI Automation is unavailable for dialog {hwnd:#x}")]
    AutomationUnavailable { hwnd: isize },
    #[error("shell integration is disabled in the configuration")]
    Disabled,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_open_path() {
        let request = IpcRequest::OpenPath(r"C:\Users\Public".to_string());
        assert!(matches!(
            IpcRequest::decode(&request.encode()),
            Ok(IpcRequest::OpenPath(path)) if path == r"C:\Users\Public"
        ));
    }

    #[test]
    fn round_trips_activate() {
        assert!(matches!(
            IpcRequest::decode("activate\n"),
            Ok(IpcRequest::Activate)
        ));
    }

    #[test]
    fn rejects_empty_and_unknown_requests() {
        assert!(IpcRequest::decode("open\t\n").is_err());
        assert!(IpcRequest::decode("explode\tC:\\\n").is_err());
        assert!(IpcRequest::decode("").is_err());
    }
}
