//! Typed handoff envelope and deterministic replay admission contract.
//!
//! S1 persists no handoff and exposes no handoff API. This module prepares the
//! exact contract the runtime lanes must use:
//!
//! 1. validate the schema;
//! 2. look up `(campaign_id, idempotency_key)` and return the previous receipt
//!    with `replayed = true` when the canonical request digest matches;
//! 3. only then evaluate expiry, lease availability and state transitions.
//!
//! A replay must not fail because the original envelope has since expired or
//! because a lease was released. A different digest under the same idempotency
//! key is a conflict, never a replacement. `risk` and `assurance` are Eco
//! fields copied from Core state; a model may not raise or lower them here.
//!
//! Decision mechanism: `DETERMINISTIC`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const HANDOFF_SCHEMA: &str = "factory.handoff.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HandoffEnvelope {
    pub schema: String,
    pub campaign_id: String,
    pub idempotency_key: String,
    pub from_role: String,
    pub to_role: String,
    pub task: String,
    pub expected_schema: String,
    /// Core echo of the frozen Campaign risk. Never a model upsell/downsell.
    pub risk: String,
    /// Core echo of the frozen assurance. Never a model upsell/downsell.
    pub assurance: String,
    pub lease_id: Option<String>,
    pub expires_at_ms: i64,
    pub inputs: Value,
    pub constraints: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HandoffReceipt {
    pub handoff_id: String,
    pub campaign_id: String,
    pub idempotency_key: String,
    pub request_digest: String,
    pub state: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffAdmission {
    pub receipt: HandoffReceipt,
    /// True when the previous durable receipt is returned unchanged.
    pub replayed: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HandoffError {
    #[error("handoff schema is invalid")]
    InvalidSchema,
    #[error("handoff idempotency key was already used with a different request digest")]
    IdempotencyConflict,
    #[error("handoff receipt identity does not match the envelope")]
    ReceiptMismatch,
    #[error("handoff has expired")]
    Expired,
    #[error("handoff lease is unavailable")]
    LeaseUnavailable,
    #[error("handoff state does not allow this transition")]
    StateRejected,
}

impl HandoffEnvelope {
    pub fn canonical_digest(&self) -> Result<String, HandoffError> {
        let raw = serde_json::to_value(self).map_err(|_| HandoffError::InvalidSchema)?;
        Ok(sha256_hex(canonical_json(&raw).as_bytes()))
    }
}

/// Validate the schema first, then replay, then expiry/lease/state. This exact
/// order is the runtime contract.
pub fn admit_handoff(
    envelope: &HandoffEnvelope,
    existing: Option<&HandoffReceipt>,
    now_ms: i64,
    lease_available: bool,
    state_allows: bool,
) -> Result<HandoffAdmission, HandoffError> {
    if envelope.schema != HANDOFF_SCHEMA
        || envelope.campaign_id.trim().is_empty()
        || envelope.idempotency_key.trim().is_empty()
        || envelope.from_role.trim().is_empty()
        || envelope.to_role.trim().is_empty()
    {
        return Err(HandoffError::InvalidSchema);
    }
    let digest = envelope.canonical_digest()?;
    if let Some(existing) = existing {
        if existing.campaign_id != envelope.campaign_id
            || existing.idempotency_key != envelope.idempotency_key
        {
            return Err(HandoffError::ReceiptMismatch);
        }
        if existing.request_digest != digest {
            return Err(HandoffError::IdempotencyConflict);
        }
        return Ok(HandoffAdmission {
            receipt: existing.clone(),
            replayed: true,
        });
    }
    if envelope.expires_at_ms <= now_ms {
        return Err(HandoffError::Expired);
    }
    if !lease_available {
        return Err(HandoffError::LeaseUnavailable);
    }
    if !state_allows {
        return Err(HandoffError::StateRejected);
    }
    Ok(HandoffAdmission {
        receipt: HandoffReceipt {
            handoff_id: uuid::Uuid::new_v4().to_string(),
            campaign_id: envelope.campaign_id.clone(),
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: digest,
            state: "PENDING".into(),
            created_at_ms: now_ms,
        },
        replayed: false,
    })
}

/// Canonical JSON: object keys are sorted recursively before serialization.
/// Array order is preserved because it is semantic.
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&canonicalize(value)).expect("canonical JSON is serializable")
}

fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries = map.iter().collect::<Vec<_>>();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = serde_json::Map::new();
            for (key, value) in entries {
                sorted.insert(key.clone(), canonicalize(value));
            }
            Value::Object(sorted)
        }
        Value::Array(values) => Value::Array(values.iter().map(canonicalize).collect()),
        _ => value.clone(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope() -> HandoffEnvelope {
        HandoffEnvelope {
            schema: HANDOFF_SCHEMA.into(),
            campaign_id: "campaign".into(),
            idempotency_key: "handoff-1".into(),
            from_role: "lead".into(),
            to_role: "planner".into(),
            task: "work_graph".into(),
            expected_schema: "factory.work_graph.v1".into(),
            risk: "R1".into(),
            assurance: "STANDARD".into(),
            lease_id: Some("lease-1".into()),
            expires_at_ms: 2_000,
            inputs: serde_json::json!({"b": 2, "a": {"d": 4, "c": 3}}),
            constraints: serde_json::json!({"allowed_paths": ["src"]}),
        }
    }

    #[test]
    fn canonical_digest_ignores_object_key_order() {
        let left: HandoffEnvelope = serde_json::from_str(
            r#"{
              "schema":"factory.handoff.v1","campaignId":"campaign",
              "idempotencyKey":"handoff-1","fromRole":"lead","toRole":"planner",
              "task":"work_graph","expectedSchema":"factory.work_graph.v1",
              "risk":"R1","assurance":"STANDARD","leaseId":"lease-1",
              "expiresAtMs":2000,"inputs":{"a":{"c":3,"d":4},"b":2},
              "constraints":{"allowedPaths":["src"]}
            }"#,
        )
        .unwrap();
        let right: HandoffEnvelope = serde_json::from_str(
            r#"{
              "schema":"factory.handoff.v1","campaignId":"campaign",
              "idempotencyKey":"handoff-1","fromRole":"lead","toRole":"planner",
              "task":"work_graph","expectedSchema":"factory.work_graph.v1",
              "risk":"R1","assurance":"STANDARD","leaseId":"lease-1",
              "expiresAtMs":2000,"inputs":{"b":2,"a":{"d":4,"c":3}},
              "constraints":{"allowedPaths":["src"]}
            }"#,
        )
        .unwrap();
        assert_eq!(
            left.canonical_digest().unwrap(),
            right.canonical_digest().unwrap()
        );
        assert_eq!(left.canonical_digest().unwrap().len(), 64);
    }

    #[test]
    fn replay_is_checked_before_expiry_lease_and_state() {
        let envelope = envelope();
        let receipt = HandoffReceipt {
            handoff_id: "handoff-id".into(),
            campaign_id: envelope.campaign_id.clone(),
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: envelope.canonical_digest().unwrap(),
            state: "PENDING".into(),
            created_at_ms: 1_000,
        };
        let admission = admit_handoff(&envelope, Some(&receipt), 10_000, false, false).unwrap();
        assert!(admission.replayed);
        assert_eq!(admission.receipt, receipt);
    }

    #[test]
    fn a_different_digest_under_the_same_key_is_a_conflict() {
        let envelope = envelope();
        let receipt = HandoffReceipt {
            handoff_id: "handoff-id".into(),
            campaign_id: envelope.campaign_id.clone(),
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: "b".repeat(64),
            state: "PENDING".into(),
            created_at_ms: 1_000,
        };
        assert_eq!(
            admit_handoff(&envelope, Some(&receipt), 1_500, true, true),
            Err(HandoffError::IdempotencyConflict)
        );
    }

    #[test]
    fn a_receipt_from_another_campaign_or_key_is_rejected() {
        let envelope = envelope();
        let digest = envelope.canonical_digest().unwrap();
        let mut receipt = HandoffReceipt {
            handoff_id: "handoff-id".into(),
            campaign_id: "other-campaign".into(),
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: digest.clone(),
            state: "PENDING".into(),
            created_at_ms: 1_000,
        };
        assert_eq!(
            admit_handoff(&envelope, Some(&receipt), 1_500, true, true),
            Err(HandoffError::ReceiptMismatch)
        );
        receipt.campaign_id = envelope.campaign_id.clone();
        receipt.idempotency_key = "other-key".into();
        assert_eq!(
            admit_handoff(&envelope, Some(&receipt), 1_500, true, true),
            Err(HandoffError::ReceiptMismatch)
        );
    }

    #[test]
    fn invalid_schema_wins_before_replay_lookup() {
        let mut envelope = envelope();
        envelope.schema = "factory.handoff.v2".into();
        assert_eq!(
            admit_handoff(&envelope, None, 1_500, true, true),
            Err(HandoffError::InvalidSchema)
        );
    }

    #[test]
    fn a_new_expired_or_lease_blocked_handoff_is_rejected() {
        let envelope = envelope();
        assert_eq!(
            admit_handoff(&envelope, None, 2_000, true, true),
            Err(HandoffError::Expired)
        );
        assert_eq!(
            admit_handoff(&envelope, None, 1_500, false, true),
            Err(HandoffError::LeaseUnavailable)
        );
        assert_eq!(
            admit_handoff(&envelope, None, 1_500, true, false),
            Err(HandoffError::StateRejected)
        );
        let admission = admit_handoff(&envelope, None, 1_500, true, true).unwrap();
        assert!(!admission.replayed);
        assert_eq!(
            admission.receipt.request_digest,
            envelope.canonical_digest().unwrap()
        );
    }
}
