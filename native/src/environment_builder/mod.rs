//! Rust port of the containerized Nix/devenv environment builder.
//!
//! The Python implementation under `deploy/environment-builder` remains the
//! authoritative container entrypoint until this port reaches behavior parity.
//! This module is the isolated Rust builder binary and its deterministic
//! helpers: descriptor/self-test, request parsing, path policy, disk accounting
//! and cleanup, receipt construction and sandbox observation.
//!
//! The module never grants authority, credentials, network or a licence
//! decision. Core remains the authority for the frozen `EnvironmentPlan` and
//! `EnvironmentSpec`; the builder is transport and execution.
//!
//! Security: `TRUSTED_LOCAL`. A container is not isolation certification.

pub mod cli;
pub mod closure;
pub mod commands;
pub mod disk;
pub mod metadata;
pub mod nix;
pub mod path;
pub mod policy;
pub mod process;
pub mod receipt;
pub mod request;
pub mod sbom;
pub mod util;
