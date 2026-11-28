//! Script host integration (M6 Rust side, TASKS 6.1/6.2-Rust/6.10-backend):
//! sidecar supervision, stdio RPC, model access backend, frames/errors into
//! the document snapshot, `script-frames` events, registry commands.
//!
//! Layout:
//! - [`env`]      — HostEnv abstraction (Tauri app vs. tests);
//! - [`launcher`] — dev (bun) vs. packaged (compiled sidecar) launch;
//! - [`protocol`] — Rust mirror of `script-runtime/PROTOCOL.md`;
//! - [`model`]    — `model.*` op executor (DESIGN §5.2 / D-018);
//! - [`templates`]— component template gallery/loading (D-012);
//! - [`supervisor`]— lifecycle, host-call executor, frame/error store.

pub mod env;
pub mod launcher;
pub mod model;
pub mod protocol;
pub mod supervisor;
pub mod templates;
