#![forbid(unsafe_code)]
//! Installed-worker implementation. This crate is not the application API.
#[cfg(target_os = "linux")]
mod output_control;
#[cfg(target_os = "linux")]
mod session;
#[cfg(target_os = "linux")]
pub use session::{Channels, Setup, run};

#[cfg(target_os = "linux")]
pub mod client;
#[cfg(target_os = "linux")]
pub mod client_pcm;
