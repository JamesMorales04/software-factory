//! Transport-agnostic provider event-stream waiting with bounded reconnect.
//!
//! This module owns the reconnect policy, the SSE replay cursor and duplicate
//! suppression. It deliberately does not know provider terminal semantics and
//! never creates provider sessions, candidates or external effects. A caller
//! supplies the connection transport and a terminal classifier.
//!
//! A successful HTTP reconnect is not success: only a terminal classification
//! returned by the caller ends a wait successfully. A stream cut before that
//! terminal is retried up to [`SseReconnectPolicy::max_attempts`] and then
//! fails closed.
//!
//! SSE event ids are sticky per the standard. Duplicate suppression is a
//! best-effort, id-keyed filter over a bounded replay window; it is not an
//! exactly-once delivery guarantee. Inside one stream a frame is dropped when
//! its id was already observed, except that a sticky id carrying a new payload
//! is delivered. After a reconnect the first replayed frame whose id is still
//! in the window is dropped, but a following sticky-id event whose payload
//! differs from that replayed frame is delivered again. An effect can therefore
//! be applied at least once around a reconnect; callers must make effects
//! idempotent or reconcile the duplicates.

use std::{future::Future, pin::Pin, time::Duration};

use bytes::Bytes;
use futures_util::{Stream, StreamExt};

use crate::provider_reliability::{SseCursor, SseReconnectPolicy};
use crate::sse::{SseEvent, SseParser};

/// Maximum bytes for one SSE event's accumulated `data`, `event` and `id`
/// values, enforced by the `sse-core` decoder before dispatch.
pub const MAX_EVENT_RECORD_BYTES: usize = 1_048_576;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("provider stream transport failed: {message}")]
pub struct StreamTransportError {
    pub message: String,
}

impl StreamTransportError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

pub type EventChunk = Result<Bytes, StreamTransportError>;

/// One live provider event stream. Reconnects replace this value; the waiter
/// never assumes that a replacement stream resumes correctly on its own.
pub type BoxEventStream = Pin<Box<dyn Stream<Item = EventChunk> + Send>>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderStreamError {
    #[error("provider event stream connection failed: {0}")]
    Connect(String),
    #[error("provider event stream protocol error: {0}")]
    Protocol(String),
    #[error("provider SSE reconnect attempts exhausted after {attempts}")]
    ReconnectExhausted { attempts: u32 },
}

/// Opens provider event streams. The implementation must forward
/// `last_event_id` as the provider's SSE replay cursor, for example the
/// `Last-Event-ID` request header.
pub trait EventStreamConnector: Send {
    fn connect(
        &mut self,
        last_event_id: Option<&str>,
    ) -> impl Future<Output = Result<BoxEventStream, ProviderStreamError>> + Send;
}

/// Injectable sleep source. Production uses Tokio timers; tests use a
/// recording or virtual clock and never sleep for the real deadline.
pub trait WaitClock: Send + Sync {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl WaitClock for SystemClock {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalDecision<T> {
    Continue,
    Terminal(T),
    Fatal(ProviderStreamError),
}

/// Waits for one terminal event on one provider turn.
///
/// The waiter retains the last complete event id and reconnects with it after a
/// cut. Duplicate suppression is best-effort and id-keyed, not exactly-once: a
/// replayed id that is still in the bounded window is skipped for the first
/// resumed frame, and two frames with the same id and the same payload inside
/// one stream are skipped. An event that inherits the sticky SSE id but carries
/// a different payload is delivered, so a server that omits `id:` on some
/// events does not lose them. That also means a sticky payload can be delivered
/// again after a reconnect; effects must be idempotent or reconciled.
pub struct ReconnectWaiter<C> {
    connector: C,
    policy: SseReconnectPolicy,
    cursor: SseCursor,
    stream: Option<BoxEventStream>,
    last_frame_id: Option<String>,
    last_frame_data: Option<String>,
    max_record_bytes: usize,
}

impl<C: EventStreamConnector> ReconnectWaiter<C> {
    pub fn new(connector: C, policy: SseReconnectPolicy) -> Self {
        Self {
            connector,
            policy,
            cursor: SseCursor::new(),
            stream: None,
            last_frame_id: None,
            last_frame_data: None,
            max_record_bytes: MAX_EVENT_RECORD_BYTES,
        }
    }

    /// Reuse an already-open stream for the first wait attempt. Reconnects use
    /// the connector.
    pub fn with_stream(mut self, stream: BoxEventStream) -> Self {
        self.stream = Some(stream);
        self
    }

    pub fn cursor(&self) -> &SseCursor {
        &self.cursor
    }

    pub async fn wait<H, T>(
        &mut self,
        clock: &dyn WaitClock,
        mut classify: H,
    ) -> Result<T, ProviderStreamError>
    where
        H: FnMut(&SseEvent) -> TerminalDecision<T>,
    {
        self.policy
            .validate()
            .map_err(ProviderStreamError::Protocol)?;
        // The reconnect bound is per turn/wait. The replay cursor is retained
        // across turns so a later reconnect still resumes from the last event.
        self.cursor.reset_reconnects();
        let mut stream = match self.stream.take() {
            Some(stream) => stream,
            None => {
                self.reset_frame_identity();
                self.connector
                    .connect(self.cursor.last_event_id.as_deref())
                    .await?
            }
        };
        let mut parser = SseParser::new(self.max_record_bytes);
        let result = 'wait: loop {
            match stream.next().await {
                Some(Ok(chunk)) => {
                    let frames = match parser.push(&chunk) {
                        Ok(frames) => frames,
                        Err(error) => {
                            break 'wait Err(ProviderStreamError::Protocol(error.to_string()));
                        }
                    };
                    for frame in frames {
                        match self.frame_is_duplicate(&frame) {
                            Ok(true) => continue,
                            Ok(false) => {}
                            Err(error) => {
                                break 'wait Err(ProviderStreamError::Protocol(error));
                            }
                        }
                        match classify(&frame) {
                            TerminalDecision::Continue => {}
                            TerminalDecision::Terminal(value) => break 'wait Ok(value),
                            TerminalDecision::Fatal(error) => break 'wait Err(error),
                        }
                    }
                    continue 'wait;
                }
                Some(Err(error)) => {
                    tracing::debug!(%error, "provider event stream cut; reconnecting");
                }
                None => {
                    tracing::debug!("provider event stream ended before terminal evidence");
                }
            }
            let delay = self.cursor.reconnect(&self.policy).map_err(|_| {
                ProviderStreamError::ReconnectExhausted {
                    attempts: self.cursor.reconnects,
                }
            })?;
            clock.sleep(delay).await;
            parser = SseParser::new(self.max_record_bytes);
            self.reset_frame_identity();
            stream = self
                .connector
                .connect(self.cursor.last_event_id.as_deref())
                .await?;
        };
        self.stream = Some(stream);
        result
    }

    fn reset_frame_identity(&mut self) {
        self.last_frame_id = None;
        self.last_frame_data = None;
    }

    /// Returns `true` when the frame is a best-effort duplicate of an id that
    /// was already observed and must not reach the classifier.
    ///
    /// The SSE id is sticky: an event without an `id:` field keeps the previous
    /// one. A same-id frame is therefore only duplicate evidence when its payload
    /// is also identical. A changed id is checked against the bounded replay
    /// window; reconnects reset the identity so the first resumed frame is
    /// checked against that window even when it repeats the same id. A following
    /// sticky-id frame with a different payload is delivered again.
    fn frame_is_duplicate(&mut self, frame: &SseEvent) -> Result<bool, String> {
        let Some(id) = frame.id.as_deref() else {
            return Ok(false);
        };
        let same_id = self.last_frame_id.as_deref() == Some(id);
        if same_id && self.last_frame_data.as_deref() == Some(frame.data.as_str()) {
            return Ok(true);
        }
        if same_id {
            // The event inherited the sticky id but carries a new payload.
            self.last_frame_data = Some(frame.data.clone());
            return Ok(false);
        }
        self.last_frame_id = Some(id.to_owned());
        self.last_frame_data = Some(frame.data.clone());
        self.cursor.observe(Some(id)).map(|is_new| !is_new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    struct IterConnector {
        scripts: VecDeque<Vec<EventChunk>>,
        cursors: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl EventStreamConnector for IterConnector {
        fn connect(
            &mut self,
            last_event_id: Option<&str>,
        ) -> impl Future<Output = Result<BoxEventStream, ProviderStreamError>> + Send {
            self.cursors
                .lock()
                .expect("cursor log")
                .push(last_event_id.map(str::to_owned));
            let chunks = self.scripts.pop_front().unwrap_or_default();
            async move { Ok(Box::pin(futures_util::stream::iter(chunks)) as BoxEventStream) }
        }
    }

    struct ZeroClock;

    impl WaitClock for ZeroClock {
        fn sleep(&self, _duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
            Box::pin(std::future::ready(()))
        }
    }

    fn event(id: &str, kind: &str) -> String {
        format!(
            "id: {id}\ndata: {{\"type\":\"{kind}\",\"properties\":{{\"sessionID\":\"ses_1\"}}}}\n\n"
        )
    }

    fn bare_event(kind: &str) -> String {
        format!("data: {{\"type\":\"{kind}\",\"properties\":{{\"sessionID\":\"ses_1\"}}}}\n\n")
    }

    #[tokio::test]
    async fn terminal_event_completes_and_distinct_event_ids_are_delivered_once() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([vec![
                Ok(Bytes::from(event("e1", "message.updated"))),
                Ok(Bytes::from(event("e2", "message.updated"))),
                Ok(Bytes::from(event("e3", "session.idle"))),
            ]]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 2,
                base_delay_ms: 1,
                max_delay_ms: 2,
            },
        );
        let mut effects = 0;
        let terminal = waiter
            .wait(&ZeroClock, |frame| {
                if frame.data.contains("session.idle") {
                    TerminalDecision::Terminal("idle")
                } else {
                    effects += 1;
                    TerminalDecision::Continue
                }
            })
            .await
            .unwrap();
        assert_eq!(terminal, "idle");
        assert_eq!(effects, 2);
        assert_eq!(*cursors.lock().unwrap(), vec![None]);
    }

    #[tokio::test]
    async fn duplicate_ids_with_the_same_payload_do_not_repeat_effects() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([vec![
                Ok(Bytes::from(event("e1", "message.updated"))),
                Ok(Bytes::from(event("e1", "message.updated"))),
                Ok(Bytes::from(event("e2", "session.idle"))),
            ]]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 2,
                base_delay_ms: 1,
                max_delay_ms: 2,
            },
        );
        let mut effects = 0;
        let terminal = waiter
            .wait(&ZeroClock, |frame| {
                if frame.data.contains("session.idle") {
                    TerminalDecision::Terminal("idle")
                } else {
                    effects += 1;
                    TerminalDecision::Continue
                }
            })
            .await
            .unwrap();
        assert_eq!(terminal, "idle");
        assert_eq!(effects, 1, "a repeated event id must not repeat an effect");
        assert_eq!(*cursors.lock().unwrap(), vec![None]);
    }

    #[tokio::test]
    async fn replayed_event_is_not_reapplied_after_a_reconnect() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([
                vec![Ok(Bytes::from(event("e1", "message.updated")))],
                vec![
                    Ok(Bytes::from(event("e1", "message.updated"))),
                    Ok(Bytes::from(event("e2", "session.idle"))),
                ],
            ]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 1,
                base_delay_ms: 1,
                max_delay_ms: 1,
            },
        );
        let mut effects = 0;
        let terminal = waiter
            .wait(&ZeroClock, |frame| {
                if frame.data.contains("session.idle") {
                    TerminalDecision::Terminal("idle")
                } else {
                    effects += 1;
                    TerminalDecision::Continue
                }
            })
            .await
            .unwrap();
        assert_eq!(terminal, "idle");
        assert_eq!(effects, 1, "the replayed event must not be applied twice");
        assert_eq!(
            *cursors.lock().unwrap(),
            vec![None, Some("e1".into())],
            "the reconnect resumes from the last applied event id"
        );
    }

    #[tokio::test]
    async fn sticky_id_replay_after_a_reconnect_can_repeat_a_payload() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([
                vec![
                    Ok(Bytes::from(event("e1", "message.updated"))),
                    Ok(Bytes::from(bare_event("message.part.updated"))),
                ],
                vec![
                    Ok(Bytes::from(event("e1", "message.updated"))),
                    Ok(Bytes::from(bare_event("message.part.updated"))),
                    Ok(Bytes::from(event("e2", "session.idle"))),
                ],
            ]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 1,
                base_delay_ms: 1,
                max_delay_ms: 1,
            },
        );
        let mut effects = Vec::new();
        let terminal = waiter
            .wait(&ZeroClock, |frame| {
                if frame.data.contains("session.idle") {
                    TerminalDecision::Terminal("idle")
                } else {
                    effects.push((frame.id.clone(), frame.data.clone()));
                    TerminalDecision::Continue
                }
            })
            .await
            .unwrap();
        assert_eq!(terminal, "idle");
        // Delivery is at-least-once, not exactly-once: the replayed anchor
        // frame is suppressed by id, but the sticky-id payload that follows it
        // is delivered a second time because its payload is new to this stream.
        assert_eq!(
            effects.len(),
            3,
            "the sticky-id payload repeats after reconnect"
        );
        for (index, (id, _)) in effects.iter().enumerate() {
            assert_eq!(
                id.as_deref(),
                Some("e1"),
                "frame {index} must carry the sticky id e1"
            );
        }
        assert_eq!(effects[1].1, effects[2].1);
        assert_eq!(*cursors.lock().unwrap(), vec![None, Some("e1".into())]);
    }

    #[tokio::test]
    async fn sticky_id_does_not_suppress_events_without_their_own_id() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([vec![
                Ok(Bytes::from(event("e1", "message.updated"))),
                Ok(Bytes::from(bare_event("message.part.updated"))),
                Ok(Bytes::from(event("e2", "session.idle"))),
            ]]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 1,
                base_delay_ms: 1,
                max_delay_ms: 1,
            },
        );
        let mut effects = 0;
        waiter
            .wait(&ZeroClock, |frame| {
                if frame.data.contains("session.idle") {
                    TerminalDecision::Terminal(())
                } else {
                    effects += 1;
                    TerminalDecision::Continue
                }
            })
            .await
            .unwrap();
        assert_eq!(effects, 2);
        assert_eq!(*cursors.lock().unwrap(), vec![None]);
    }

    #[tokio::test]
    async fn missing_terminal_exhausts_reconnect_budget() {
        let cursors = Arc::new(Mutex::new(Vec::new()));
        let connector = IterConnector {
            scripts: VecDeque::from([
                vec![Ok(Bytes::from(event("e1", "message.updated")))],
                vec![Ok(Bytes::from(event("e1", "message.updated")))],
                vec![Ok(Bytes::from(event("e1", "message.updated")))],
            ]),
            cursors: cursors.clone(),
        };
        let mut waiter = ReconnectWaiter::new(
            connector,
            SseReconnectPolicy {
                max_attempts: 2,
                base_delay_ms: 1,
                max_delay_ms: 2,
            },
        );
        let error = waiter
            .wait(&ZeroClock, |_| TerminalDecision::<()>::Continue)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ProviderStreamError::ReconnectExhausted { attempts: 2 }
        ));
        assert_eq!(
            *cursors.lock().unwrap(),
            vec![None, Some("e1".into()), Some("e1".into())]
        );
    }
}
