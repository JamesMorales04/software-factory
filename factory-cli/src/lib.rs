//! Portable pieces of the `factory` CLI shared by the Linux/WSL2 binary and
//! the Windows launcher. Everything in this crate is cross-platform logic with
//! injectable command execution so it can be tested without Windows or Podman.

pub mod command;
pub mod path_policy;
pub mod report;
pub mod secret_boundary;
pub mod text;
pub mod windows_launcher;
