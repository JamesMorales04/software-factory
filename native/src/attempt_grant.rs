//! Core-signed grants that bind a Supervisor workspace allocation to one
//! authorized Attempt lease. Possession of the Supervisor admin bearer alone is
//! not enough to allocate an arbitrary workspace.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MIN_KEY_BYTES: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttemptGrantClaims {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub repository: String,
    pub base_commit: String,
    pub action_spec_sha256: String,
    pub expires_at_ms: i64,
}

pub fn sign(key: &[u8], claims: &AttemptGrantClaims) -> Result<String, String> {
    if key.len() < MIN_KEY_BYTES {
        return Err("Attempt grant key must be at least 32 bytes".into());
    }
    let payload = serde_json::to_vec(claims).map_err(|_| "Attempt grant claims are invalid")?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let tag = ring::hmac::sign(&key, &payload);
    let envelope = serde_json::to_vec(&serde_json::json!({
        "claims": claims,
        "signature": hex(tag.as_ref())
    }))
    .map_err(|_| "Attempt grant claims are invalid")?;
    Ok(hex(&envelope))
}

pub fn parse(grant: &str) -> Result<AttemptGrantClaims, String> {
    if grant.is_empty() || grant.len() > 2048 {
        return Err("Attempt grant is malformed".into());
    }
    let bytes = decode_hex(grant)?;
    #[derive(serde::Deserialize)]
    struct Envelope {
        claims: AttemptGrantClaims,
        signature: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(&bytes).map_err(|_| "Attempt grant is malformed")?;
    if envelope.signature.len() != 64
        || !envelope
            .signature
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Attempt grant signature is malformed".into());
    }
    Ok(envelope.claims)
}

pub fn signature(grant: &str) -> Result<String, String> {
    let bytes = decode_hex(grant)?;
    #[derive(serde::Deserialize)]
    struct Envelope {
        signature: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(&bytes).map_err(|_| "Attempt grant is malformed")?;
    Ok(envelope.signature)
}

pub fn verify(
    key: &[u8],
    grant: &str,
    expected: &AttemptGrantClaims,
    now_ms: i64,
) -> Result<(), String> {
    if key.len() < MIN_KEY_BYTES {
        return Err("Attempt grant key must be at least 32 bytes".into());
    }
    if expected.expires_at_ms <= now_ms {
        return Err("Attempt grant has expired".into());
    }
    let payload = serde_json::to_vec(expected).map_err(|_| "Attempt grant claims are invalid")?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let actual = signature(grant)?;
    if !verify_hex_signature(&key, &payload, &actual) {
        return Err("Attempt grant signature is invalid".into());
    }
    Ok(())
}

pub fn workspace_capability(
    key: &[u8],
    workspace_id: &str,
    attempt_id: &str,
    generation: i64,
    expires_at_ms: i64,
) -> Result<String, String> {
    if key.len() < MIN_KEY_BYTES {
        return Err("Workspace capability key must be at least 32 bytes".into());
    }
    let payload = format!(
        "factory-workspace-capability-v1\0{workspace_id}\0{attempt_id}\0{generation}\0{expires_at_ms}"
    );
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let tag = ring::hmac::sign(&key, payload.as_bytes());
    Ok(hex(tag.as_ref()))
}

pub fn verify_workspace_capability(
    key: &[u8],
    capability: &str,
    workspace_id: &str,
    attempt_id: &str,
    generation: i64,
    expires_at_ms: i64,
    now_ms: i64,
) -> Result<(), String> {
    if expires_at_ms <= now_ms {
        return Err("Workspace capability has expired".into());
    }
    if key.len() < MIN_KEY_BYTES {
        return Err("Workspace capability key must be at least 32 bytes".into());
    }
    let payload = format!(
        "factory-workspace-capability-v1\0{workspace_id}\0{attempt_id}\0{generation}\0{expires_at_ms}"
    );
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    if !verify_hex_signature(&key, payload.as_bytes(), capability) {
        return Err("Workspace capability is invalid".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationGrantClaims {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub workspace_id: String,
    pub operation: String,
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub checks: Vec<Vec<String>>,
    pub request_sha256: String,
    pub nonce: String,
    pub expires_at_ms: i64,
}

pub fn sign_operation(key: &[u8], claims: &OperationGrantClaims) -> Result<String, String> {
    if key.len() < MIN_KEY_BYTES {
        return Err("Operation grant key must be at least 32 bytes".into());
    }
    let payload = serde_json::to_vec(claims).map_err(|_| "Operation grant claims are invalid")?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut input = b"factory-operation-grant-v1\0".to_vec();
    input.extend_from_slice(&payload);
    let tag = ring::hmac::sign(&key, &input);
    let envelope = serde_json::to_vec(&serde_json::json!({
        "claims": claims,
        "signature": hex(tag.as_ref())
    }))
    .map_err(|_| "Operation grant claims are invalid")?;
    Ok(hex(&envelope))
}

pub fn parse_operation(grant: &str) -> Result<OperationGrantClaims, String> {
    let bytes = decode_hex(grant)?;
    #[derive(serde::Deserialize)]
    struct Envelope {
        claims: OperationGrantClaims,
        signature: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(&bytes).map_err(|_| "Operation grant is malformed")?;
    if envelope.signature.len() != 64
        || !envelope
            .signature
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Operation grant signature is malformed".into());
    }
    Ok(envelope.claims)
}

pub fn verify_operation(
    key: &[u8],
    grant: &str,
    expected: &OperationGrantClaims,
    now_ms: i64,
) -> Result<(), String> {
    if expected.expires_at_ms <= now_ms {
        return Err("Operation grant has expired".into());
    }
    let bytes = decode_hex(grant)?;
    #[derive(serde::Deserialize)]
    struct Envelope {
        claims: OperationGrantClaims,
        signature: String,
    }
    let envelope: Envelope =
        serde_json::from_slice(&bytes).map_err(|_| "Operation grant is malformed")?;
    if envelope.claims != *expected {
        return Err("Operation grant does not match the request".into());
    }
    let payload = serde_json::to_vec(expected).map_err(|_| "Operation grant claims are invalid")?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut input = b"factory-operation-grant-v1\0".to_vec();
    input.extend_from_slice(&payload);
    if !verify_hex_signature(&key, &input, &envelope.signature) {
        return Err("Operation grant signature is invalid".into());
    }
    Ok(())
}

pub fn request_digest(value: &serde_json::Value) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|_| "request digest encoding failed")?;
    Ok(hex(Sha256::digest(&bytes).as_ref()))
}

pub fn digest(claims: &AttemptGrantClaims) -> Result<String, String> {
    let payload = serde_json::to_vec(claims).map_err(|_| "Attempt grant claims are invalid")?;
    Ok(hex(Sha256::digest(&payload).as_ref()))
}

fn decode_hex(value: &str) -> Result<Vec<u8>, String> {
    if !value.len().is_multiple_of(2) || value.len() > 4096 {
        return Err("Attempt grant is malformed".into());
    }
    value
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let text =
                std::str::from_utf8(pair).map_err(|_| "Attempt grant is malformed".to_string())?;
            u8::from_str_radix(text, 16).map_err(|_| "Attempt grant is malformed".to_string())
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Verify a wire-format HMAC-SHA256 tag encoded as lowercase hex.
///
/// The envelope digest and hex encoding are unchanged; only the comparison is
/// delegated to `ring`'s constant-time verifier. A malformed hex value is a
/// verification failure, never a panic or a different accepted encoding.
fn verify_hex_signature(key: &ring::hmac::Key, message: &[u8], signature_hex: &str) -> bool {
    // Preserve the existing wire requirement: exactly 64 lowercase hex digits.
    if signature_hex.len() != 64
        || !signature_hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    {
        return false;
    }
    let Ok(signature) = decode_hex(signature_hex) else {
        return false;
    };
    ring::hmac::verify(key, message, &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims() -> AttemptGrantClaims {
        AttemptGrantClaims {
            attempt_id: "attempt-a".into(),
            worker_id: "worker-a".into(),
            generation: 3,
            repository: "/projects/alpha".into(),
            base_commit: "0123456789abcdef0123456789abcdef01234567".into(),
            action_spec_sha256: "a".repeat(64),
            expires_at_ms: 2_000,
        }
    }

    #[test]
    fn grant_is_bound_to_every_claim_and_expiry() {
        let key = b"attempt-grant-key-0123456789abcdef";
        let grant = sign(key, &claims()).unwrap();
        assert!(verify(key, &grant, &claims(), 1_000).is_ok());
        assert!(verify(key, &grant, &claims(), 2_000).is_err());
        let mut changed = claims();
        changed.attempt_id = "attempt-b".into();
        assert!(verify(key, &grant, &changed, 1_000).is_err());
        let mut changed = claims();
        changed.base_commit = "f".repeat(40);
        assert!(verify(key, &grant, &changed, 1_000).is_err());
        assert!(verify(b"short", &grant, &claims(), 1_000).is_err());
        assert!(verify(key, "not-hex", &claims(), 1_000).is_err());
    }

    #[test]
    fn grant_wire_format_and_hmac_tag_are_unchanged() {
        let key = b"attempt-grant-key-0123456789abcdef";
        let grant = sign(key, &claims()).unwrap();
        assert_eq!(
            grant,
            "7b22636c61696d73223a7b22616374696f6e5f737065635f736861323536223a2261616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161616161222c22617474656d70745f6964223a22617474656d70742d61222c22626173655f636f6d6d6974223a2230313233343536373839616263646566303132333435363738396162636465663031323334353637222c22657870697265735f61745f6d73223a323030302c2267656e65726174696f6e223a332c227265706f7369746f7279223a222f70726f6a656374732f616c706861222c22776f726b65725f6964223a22776f726b65722d61227d2c227369676e6174757265223a2230333566373165643437323563653865376137313734373961343134316638303561343361343734353734323066316133316466666562636337646636373561227d"
        );
        assert!(verify(key, &grant, &claims(), 1_000).is_ok());
    }

    #[test]
    fn grant_rejects_tampered_and_wrong_length_signatures() {
        let key = b"attempt-grant-key-0123456789abcdef";
        let grant = sign(key, &claims()).unwrap();
        let bytes = decode_hex(&grant).unwrap();
        let mut envelope: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let canonical = envelope["signature"].as_str().unwrap().to_ascii_uppercase();
        envelope["signature"] = serde_json::Value::String(canonical);
        let uppercase = hex(&serde_json::to_vec(&envelope).unwrap());
        assert!(verify(key, &uppercase, &claims(), 1_000).is_err());
        envelope["signature"] = serde_json::Value::String("0".repeat(64));
        let tampered = hex(&serde_json::to_vec(&envelope).unwrap());
        assert!(verify(key, &tampered, &claims(), 1_000).is_err());
        envelope["signature"] = serde_json::Value::String("00".repeat(31));
        let short = hex(&serde_json::to_vec(&envelope).unwrap());
        assert!(verify(key, &short, &claims(), 1_000).is_err());
        envelope["signature"] = serde_json::Value::String("zz".repeat(32));
        let non_hex = hex(&serde_json::to_vec(&envelope).unwrap());
        assert!(verify(key, &non_hex, &claims(), 1_000).is_err());
    }

    #[test]
    fn workspace_capability_rejects_tampering_expiry_and_short_keys() {
        let key = b"attempt-grant-key-0123456789abcdef";
        let capability = workspace_capability(key, "workspace-a", "attempt-a", 3, 2_000).unwrap();
        assert!(
            verify_workspace_capability(
                key,
                &capability,
                "workspace-a",
                "attempt-a",
                3,
                2_000,
                1_000
            )
            .is_ok()
        );
        assert!(
            verify_workspace_capability(
                key,
                &capability,
                "workspace-a",
                "attempt-a",
                3,
                2_000,
                2_000
            )
            .is_err()
        );
        let mut tampered = capability.clone();
        let first = tampered.remove(0);
        tampered.insert(0, if first == '0' { '1' } else { '0' });
        assert!(
            verify_workspace_capability(
                key,
                &tampered,
                "workspace-a",
                "attempt-a",
                3,
                2_000,
                1_000
            )
            .is_err()
        );
        let mut tampered = capability.clone();
        tampered.push('0');
        assert!(
            verify_workspace_capability(
                key,
                &tampered,
                "workspace-a",
                "attempt-a",
                3,
                2_000,
                1_000
            )
            .is_err()
        );
        assert!(
            verify_workspace_capability(
                b"short",
                &capability,
                "workspace-a",
                "attempt-a",
                3,
                2_000,
                1_000
            )
            .is_err()
        );
    }

    #[test]
    fn operation_grant_is_bound_to_workspace_generation_operation_and_scope() {
        let key = b"attempt-grant-key-0123456789abcdef";
        let claims = OperationGrantClaims {
            attempt_id: "attempt-a".into(),
            worker_id: "worker-a".into(),
            generation: 4,
            workspace_id: "workspace-a".into(),
            operation: "write".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: vec!["generated".into()],
            checks: vec![vec!["grep".into(), "-q".into(), "ok".into()]],
            request_sha256: "b".repeat(64),
            nonce: "nonce-a".into(),
            expires_at_ms: 2_000,
        };
        let grant = sign_operation(key, &claims).unwrap();
        assert!(verify_operation(key, &grant, &claims, 1_000).is_ok());
        assert!(verify_operation(key, &grant, &claims, 2_000).is_err());
        let mut changed = claims.clone();
        changed.generation = 5;
        assert!(verify_operation(key, &grant, &changed, 1_000).is_err());
        let mut changed = claims.clone();
        changed.allowed_paths = vec!["README.md".into()];
        assert!(verify_operation(key, &grant, &changed, 1_000).is_err());
        let mut changed = claims.clone();
        changed.excluded_paths = vec!["secrets".into()];
        assert!(verify_operation(key, &grant, &changed, 1_000).is_err());
        let mut changed = claims.clone();
        changed.operation = "finalize".into();
        assert!(verify_operation(key, &grant, &changed, 1_000).is_err());
        let mut changed = claims;
        changed.request_sha256 = "c".repeat(64);
        assert!(verify_operation(key, &grant, &changed, 1_000).is_err());
    }
}
