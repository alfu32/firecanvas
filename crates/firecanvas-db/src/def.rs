//! Connection definitions — re-exported from `firecanvas-core` (decision
//! D-016: core owns the canonical serialization types, since `.fcx`
//! documents embed connection *definitions*; this crate owns the runtime
//! drivers and secret resolution).
//!
//! Everything that used to live here (`DbDriver`, `ConnectionDef`) now lives
//! in `firecanvas_core::connections` with serde derives for `.fcx`
//! persistence; the re-export below keeps `crate::def::…` imports working
//! unchanged throughout this crate.

pub use firecanvas_core::{ConnectionDef, DbDriver};
