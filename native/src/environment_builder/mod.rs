//! Rust port of the containerized Nix/devenv environment builder.
//!
//! This module is the Rust builder binary and its deterministic helpers:
//! descriptor/self-test, request parsing, path policy, disk accounting and
//! cleanup, receipt construction and sandbox observation. The image entrypoint
//! is `/usr/local/bin/factory-environment-builder`; the retired Python builder
//! is not part of the tracked tree.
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
