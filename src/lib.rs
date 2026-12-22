pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod db;
pub mod filter;
pub mod keybinds;
pub mod model;
pub mod profiler;
pub mod snapshot;
pub mod sort;
pub mod store;

#[cfg(not(target_arch = "wasm32"))]
pub mod plugins;
#[cfg(not(target_arch = "wasm32"))]
pub mod web_entry;
#[cfg(target_arch = "wasm32")]
pub mod web;

// Re-exported from src/plugins/ — keeps all existing crate::plugin / crate::proxy / crate::workers paths working.
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::plugin;
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::proxy;
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::workers;
