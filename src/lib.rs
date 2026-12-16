//! TabTPS for Pumpkin. The model is shared by native tests and the WASI component.
pub mod config;
pub mod metrics;
#[cfg(target_arch = "wasm32")]
mod plugin;
pub mod preferences;
pub mod render;
