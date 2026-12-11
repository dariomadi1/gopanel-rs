#![deny(unsafe_code)]

//! `gopanel-core` — a portable, platform-agnostic server control library.
//!
//! Mirrors the architecture observed in the original panel: a local store of managed
//! servers, an SSH executor that runs privileged commands via `sudo -S`, and a
//! set of per-service managers that read/write standard Linux server configs.

pub mod error;
pub mod exec;
pub mod export;
pub mod model;
pub mod service;
pub mod ssh;
pub mod ssh_config;
pub mod store;

pub use error::{Error, Result};
pub use model::{ConfigBackup, Host, LogEntry, OperatingSystem};
pub use ssh::SshSession;
pub use store::Store;
