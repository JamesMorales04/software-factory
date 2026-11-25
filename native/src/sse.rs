//! OpenCode SSE event framing and identity envelope.
//!
//! Framing (line endings, multi-line `data`, comments, `id`, `retry` and the
//! bounded payload limit) is delegated to the `sse-core` state machine. This
//! module keeps the incremental push API and the OpenCode-specific session
//! identity checks; it does not provide reconnect behavior or imply that the
//! event stream is a durable log.

use std::num::NonZeroUsize;

use bytes::BytesMut;
use serde_json::Value;
use sse_core::{MessageEvent, PayloadTooLargeError, SseDecoder, SseEvent as DecodedSse};

use std::fmt;

/// One complete SSE event. An event with no `data:` field is not dispatched
/// (SSE 9.2.6 dispatch rule). A present but empty `data:` field still dispatches
/// an event whose payload is empty; the parser does not filter it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// Effective SSE event type (`message` when the field is absent).
    pub event: Option<String>,
    pub data: String,
    /// The SSE `Last-Event-ID` after this event. The value is sticky, as the
    /// SSE standard requires: an event without an `id:` field keeps the last
    /// one. Callers that need "this event carried a new id" compare it with the
    /// previous frame.
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseError {
    RecordTooLarge {
        limit: usize,
    },
    InvalidEventJson,
    MissingEventType,
    InvalidEventProperties,
    MissingSessionIdentity,
    SessionIdentityMismatch {
        expected: String,
        found: String,
    },
    SessionPayloadMismatch {
        session_id: String,
        payload_id: String,
    },
}

impl fmt::Display for SseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecordTooLarge { limit } => {
                write!(f, "SSE record exceeds configured limit of {limit} bytes")
            }
            Self::InvalidEventJson => f.write_str("OpenCode SSE data is not JSON"),
            Self::MissingEventType => f.write_str("OpenCode SSE event has no type"),
            Self::InvalidEventProperties => {
                f.write_str("OpenCode SSE event properties are invalid")
            }
            Self::MissingSessionIdentity => {
                f.write_str("OpenCode SSE event has no session identity")
            }
            Self::SessionIdentityMismatch { expected, found } => write!(
                f,
                "OpenCode SSE session identity mismatch: expected {expected}, found {found}"
            ),
            Self::SessionPayloadMismatch {
                session_id,
                payload_id,
            } => write!(
                f,
                "OpenCode SSE session payload identity mismatch: event {session_id}, payload {payload_id}"
            ),
        }
    }
}

impl std::error::Error for SseError {}

/// The stable identity envelope shared by OpenCode session events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeEvent {
    pub kind: String,
    pub session_id: Option<String>,
}

impl OpenCodeEvent {
    pub fn parse(data: &str) -> Result<Self, SseError> {
        let value: Value = serde_json::from_str(data).map_err(|_| SseError::InvalidEventJson)?;
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or(SseError::MissingEventType)?
            .to_owned();
        let properties = value.get("properties");
        let session_id = match properties {
            Some(Value::Object(properties)) => properties
                .get("sessionID")
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or(SseError::InvalidEventProperties)
                })
                .transpose()?,
            Some(Value::Null) | None => None,
            Some(_) => return Err(SseError::InvalidEventProperties),
        };
        // Only session-level events carry a session object whose `info.id`
        // must equal `sessionID`. Message events carry a message `info.id`
        // (`msg_*`) inside the same envelope and are not a session identity
        // contradiction.
        if kind.starts_with("session.")
            && let (Some(session_id), Some(payload_id)) = (
                session_id.as_deref(),
                properties
                    .and_then(|properties| properties.get("info"))
                    .and_then(|info| info.get("id"))
                    .and_then(Value::as_str),
            )
            && session_id != payload_id
        {
            return Err(SseError::SessionPayloadMismatch {
                session_id: session_id.to_owned(),
                payload_id: payload_id.to_owned(),
            });
        }
        Ok(Self { kind, session_id })
    }

    pub fn require_session(&self, expected: &str) -> Result<(), SseError> {
        let found = self
            .session_id
            .as_deref()
            .ok_or(SseError::MissingSessionIdentity)?;
        if found != expected {
            return Err(SseError::SessionIdentityMismatch {
                expected: expected.to_owned(),
                found: found.to_owned(),
            });
        }
        Ok(())
    }
}

/// Incrementally parses SSE bytes with a bounded per-event payload.
///
/// `max_record_bytes` bounds the accumulated `data`, `event` and `id` values of
/// one event; emitted events are returned to the caller and are not retained by
/// this parser. An oversized event fails closed with
/// [`SseError::RecordTooLarge`] instead of being truncated.
pub struct SseParser {
    limit: usize,
    decoder: SseDecoder,
    buffer: BytesMut,
}

impl SseParser {
    pub fn new(max_record_bytes: usize) -> Self {
        let limit = max_record_bytes.max(1);
        Self {
            limit,
            decoder: SseDecoder::with_limit(NonZeroUsize::new(limit).expect("limit is non-zero")),
            buffer: BytesMut::new(),
        }
    }

    /// Feed an arbitrary byte chunk and return all events completed in it.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, SseError> {
        self.buffer.extend_from_slice(chunk);
        let mut emitted = Vec::new();
        loop {
            match self.decoder.next(&mut self.buffer) {
                None => break,
                Some(Ok(DecodedSse::Retry(_))) => {}
                Some(Ok(DecodedSse::Message(message))) => {
                    emitted.push(convert(message));
                }
                Some(Err(PayloadTooLargeError)) => {
                    return Err(SseError::RecordTooLarge { limit: self.limit });
                }
            }
        }
        Ok(emitted)
    }
}

fn convert(message: MessageEvent) -> SseEvent {
    SseEvent {
        event: Some(message.event.into_owned()),
        data: message.data,
        id: message.last_event_id.map(|id| id.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_split_crlf_and_multiline_data() {
        let mut parser = SseParser::new(128);
        assert!(parser.push(b"event: message\r").unwrap().is_empty());
        assert!(
            parser
                .push(b"\ndata: first\r\ndata: second\r")
                .unwrap()
                .is_empty()
        );
        let events = parser.push(b"\nid: cursor\r\n\r\n").unwrap();
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("message".into()),
                data: "first\nsecond".into(),
                id: Some("cursor".into()),
            }]
        );
    }

    #[test]
    fn parses_consecutive_reconnect_frames_and_ignores_comments() {
        let mut parser = SseParser::new(128);
        let events = parser
            .push(b": connected\n\ndata: one\nid: a\n\ndata: two\nid: b\n\n")
            .unwrap();
        assert_eq!(
            events,
            vec![
                SseEvent {
                    event: Some("message".into()),
                    data: "one".into(),
                    id: Some("a".into())
                },
                SseEvent {
                    event: Some("message".into()),
                    data: "two".into(),
                    id: Some("b".into())
                },
            ]
        );
    }

    #[test]
    fn sticky_id_is_inherited_by_a_frame_without_its_own_id() {
        let mut parser = SseParser::new(128);
        let events = parser.push(b"data: a\nid: 1\n\ndata: b\n\n").unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id.as_deref(), Some("1"));
        assert_eq!(events[1].data, "b");
        assert_eq!(
            events[1].id.as_deref(),
            Some("1"),
            "a frame without its own id inherits the previous id"
        );
    }

    #[test]
    fn every_byte_chunk_boundary_is_supported() {
        let input = "event: update\r\ndata: café\ndata: line 2\r\nid: 9\n\r\n".as_bytes();
        let mut parser = SseParser::new(128);
        let mut all = Vec::new();
        for byte in input {
            all.extend(parser.push(std::slice::from_ref(byte)).unwrap());
        }
        assert_eq!(
            all,
            vec![SseEvent {
                event: Some("update".into()),
                data: "café\nline 2".into(),
                id: Some("9".into()),
            }]
        );
    }

    #[test]
    fn rejects_oversized_records_with_explicit_limit() {
        let mut parser = SseParser::new(4);
        let error = parser.push(b"data: 12345\n\n").unwrap_err();
        assert_eq!(error, SseError::RecordTooLarge { limit: 4 });
    }

    #[test]
    fn ignores_unknown_fields_and_retry_only_events() {
        let mut parser = SseParser::new(128);
        let events = parser
            .push(b"x-extension: value\nretry: 100\n\ndata: real\n\n")
            .unwrap();
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("message".into()),
                data: "real".into(),
                id: None,
            }]
        );
    }

    #[test]
    fn event_without_a_data_field_is_not_dispatched() {
        let mut parser = SseParser::new(128);
        assert!(parser.push(b"event: ping\nid: 7\n\n").unwrap().is_empty());
    }

    #[test]
    fn empty_data_still_dispatches_the_empty_payload() {
        let mut parser = SseParser::new(128);
        let events = parser.push(b"data:\n\n").unwrap();
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("message".into()),
                data: String::new(),
                id: None,
            }]
        );
    }

    #[test]
    fn invalid_utf8_data_is_bounded_and_never_becomes_a_valid_envelope() {
        let mut parser = SseParser::new(128);
        let frames = parser.push(b"data: \xff\xfe\n\n").unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(
            OpenCodeEvent::parse(&frames[0].data),
            Err(SseError::InvalidEventJson)
        );
    }

    #[test]
    fn parses_session_event_identity_and_payload_identity() {
        let event = OpenCodeEvent::parse(
            r#"{"id":"evt_1","type":"session.created","properties":{"sessionID":"ses_1","info":{"id":"ses_1"}}}"#,
        )
        .unwrap();
        assert_eq!(event.kind, "session.created");
        assert_eq!(event.session_id.as_deref(), Some("ses_1"));
        event.require_session("ses_1").unwrap();
    }

    #[test]
    fn rejects_session_event_for_different_expected_identity() {
        let event = OpenCodeEvent::parse(
            r#"{"type":"session.deleted","properties":{"sessionID":"ses_other","info":{"id":"ses_other"}}}"#,
        )
        .unwrap();
        assert!(matches!(
            event.require_session("ses_expected"),
            Err(SseError::SessionIdentityMismatch { .. })
        ));
    }

    #[test]
    fn rejects_disagreeing_session_and_payload_ids() {
        assert!(matches!(
            OpenCodeEvent::parse(
                r#"{"type":"session.updated","properties":{"sessionID":"ses_event","info":{"id":"ses_payload"}}}"#,
            ),
            Err(SseError::SessionPayloadMismatch { .. })
        ));
    }

    #[test]
    fn message_event_identity_is_not_treated_as_a_session_identity() {
        let event = OpenCodeEvent::parse(
            r#"{"type":"message.updated","properties":{"sessionID":"ses_1","info":{"id":"msg_1","role":"assistant"}}}"#,
        )
        .unwrap();
        assert_eq!(event.kind, "message.updated");
        assert_eq!(event.session_id.as_deref(), Some("ses_1"));
        event.require_session("ses_1").unwrap();
    }

    #[test]
    fn global_connection_event_does_not_claim_session_identity() {
        let event = OpenCodeEvent::parse(r#"{"type":"server.connected"}"#).unwrap();
        assert_eq!(event.session_id, None);
        assert_eq!(
            event.require_session("ses_1"),
            Err(SseError::MissingSessionIdentity)
        );
    }

    #[test]
    fn rejects_malformed_or_untyped_event_data() {
        assert_eq!(
            OpenCodeEvent::parse("not json"),
            Err(SseError::InvalidEventJson)
        );
        assert_eq!(OpenCodeEvent::parse("{}"), Err(SseError::MissingEventType));
    }
}
