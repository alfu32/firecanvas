//! Host environment abstraction: decouples the script-supervisor core from
//! Tauri so message handling, supervision and model ops are unit-testable
//! headlessly (firecanvas-core stays headless; the same idea applies here).
//!
//! In the app: [`TauriEnv`] wraps an `AppHandle` and routes `with_app_state`
//! to the managed [`AppState`] and `emit` to Tauri events.
//! In tests: [`TestEnv`] owns an `AppState` and records emitted events.

use serde_json::Value;
use std::sync::Mutex;

use crate::state::AppState;

/// What the supervisor core needs from its surroundings.
pub trait HostEnv: Send + Sync {
    /// Run `f` with access to the shared application state. Implementations
    /// must be safe to call from any thread (the supervisor's reader thread).
    fn with_app_state(&self, f: &mut dyn FnMut(&AppState));

    /// Emit a front-end event (`document-changed`, `script-frames`, …).
    fn emit(&self, event: &str, payload: Value);

    /// Log a backend-side diagnostic (reader-thread failures, protocol
    /// issues). App log only — never surfaced as a script error.
    fn log(&self, message: &str);
}

/// Tauri-backed environment (production).
pub struct TauriEnv {
    pub app: tauri::AppHandle,
}

impl HostEnv for TauriEnv {
    fn with_app_state(&self, f: &mut dyn FnMut(&AppState)) {
        let state = self.app.state::<AppState>();
        f(&state);
    }

    fn emit(&self, event: &str, payload: Value) {
        use tauri::Emitter;
        let _ = self.app.emit(event, payload);
    }

    fn log(&self, message: &str) {
        log_line(message);
    }
}

/// Stderr is the sidecar's log channel (PROTOCOL.md §7: stdout is RPC-only);
/// the Rust backend logs diagnostics the same way.
pub fn log_line(message: &str) {
    eprintln!("[firecanvas:script-host] {message}");
}

#[cfg(test)]
pub(crate) mod test_env {
    use super::*;

    /// Test double: owned state + captured events.
    pub struct TestEnv {
        pub state: AppState,
        pub events: Mutex<Vec<(String, Value)>>,
    }

    impl TestEnv {
        pub fn new() -> Self {
            Self { state: AppState::new(), events: Mutex::new(Vec::new()) }
        }

        pub fn events(&self) -> Vec<(String, Value)> {
            self.events.lock().unwrap().clone()
        }
    }

    impl HostEnv for TestEnv {
        fn with_app_state(&self, f: &mut dyn FnMut(&AppState)) {
            f(&self.state);
        }
        fn emit(&self, event: &str, payload: Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn log(&self, message: &str) {
            log_line(message);
        }
    }
}
