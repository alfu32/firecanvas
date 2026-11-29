//! Ask before unsaved work is lost when the window closes (#106).

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::state::AppState;

fn unsaved(app: &AppHandle) -> bool {
    app.state::<AppState>().history.lock().expect("history mutex poisoned").unsaved()
}

/// Whether closing may go on. If not, the user is asked, and agreeing closes
/// the window.
pub fn may_close(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window("main") else { return true };
    if !unsaved(app) {
        return true;
    }
    app.dialog()
        .message("The document has unsaved changes. Close without saving?")
        .title("Unsaved changes")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom("Discard changes".into(), "Cancel".into()))
        .parent(&window)
        .show(move |discard| {
            if discard {
                // destroy skips the close request that brought us here
                let _ = window.destroy();
            }
        });
    false
}
