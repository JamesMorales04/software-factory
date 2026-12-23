//! Deterministic SHA-256 helpers for non-security identity digests.
//!
//! Access/session code does not live here; this utility only formats stable
//! lowercase hex digests for evidence, idempotency and request identities.

use sha2::{Digest, Sha256};

pub fn sha256_hex(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
