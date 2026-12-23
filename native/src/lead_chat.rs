//! Bounded, redacted Lead conversation context for assessment and planning.
//!
//! Operator messages, answered Lead questions and the latest PlanSummary are
//! durable request-local conversation. This module turns them into a bounded
//! untrusted-data projection for model prompts. It never grants authority,
//! scope, budgets, tools or acceptance; secrets are redacted and oversized
//! input is truncated explicitly with omitted counts.

use serde::{Deserialize, Serialize};

use crate::autonomy_charter::{LeadQuestion, LeadQuestionStatus, PlanSummary};
use crate::db::IntakeMessageRecord;

pub const MAX_CONVERSATION_MESSAGES: usize = 20;
pub const MAX_CONVERSATION_QUESTIONS: usize = 20;
pub const MAX_CONVERSATION_CHARS: usize = 8_000;
pub const MAX_MESSAGE_CHARS: usize = 2_000;
pub const MAX_ANSWER_CHARS: usize = 1_500;
pub const MAX_SUMMARY_FIELD_CHARS: usize = 500;
pub const MAX_SUMMARY_LIST_ITEMS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessage {
    pub id: String,
    pub role: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationAnswer {
    pub question_id: String,
    pub prompt: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPlanSummary {
    pub digest: String,
    pub what: String,
    pub changes: Vec<String>,
    pub tools_to_install: Vec<String>,
    pub verification_summary: String,
    pub risk_summary: String,
    pub external_effects: Vec<String>,
    pub budget_summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeadConversationContext {
    pub messages: Vec<ConversationMessage>,
    pub answered_questions: Vec<ConversationAnswer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_summary: Option<ConversationPlanSummary>,
    pub omitted_messages: usize,
    pub omitted_questions: usize,
    pub context_sha256: String,
}

fn sanitize_text(value: &str, max_chars: usize) -> String {
    let cleaned = crate::telemetry::redact(value)
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .take(max_chars)
        .collect::<String>();
    let trimmed = cleaned.trim();
    if trimmed.len() <= max_chars {
        trimmed.to_owned()
    } else {
        trimmed.chars().take(max_chars).collect()
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Build a bounded conversation projection. Latest messages win when bounds
/// are exceeded; the omitted count makes truncation explicit instead of silent.
pub fn build_conversation_context(
    messages: &[IntakeMessageRecord],
    questions: &[LeadQuestion],
    summary: Option<&PlanSummary>,
) -> LeadConversationContext {
    let mut kept_reversed = Vec::new();
    let mut used_chars = 0usize;
    for message in messages.iter().rev() {
        if kept_reversed.len() >= MAX_CONVERSATION_MESSAGES {
            break;
        }
        let remaining = MAX_CONVERSATION_CHARS.saturating_sub(used_chars);
        if remaining == 0 {
            break;
        }
        let body = sanitize_text(
            &message.body,
            MAX_MESSAGE_CHARS.min(remaining.saturating_sub(64).max(1)),
        );
        if body.is_empty() {
            continue;
        }
        used_chars = used_chars.saturating_add(body.len()).saturating_add(64);
        kept_reversed.push(ConversationMessage {
            id: message.id.clone(),
            role: sanitize_text(&message.role, 64),
            body,
            created_at: message.created_at.clone(),
        });
    }
    kept_reversed.reverse();
    let omitted_messages = messages.len().saturating_sub(kept_reversed.len());

    let answered: Vec<&LeadQuestion> = questions
        .iter()
        .filter(|question| {
            question.status == LeadQuestionStatus::Answered
                && question
                    .answer
                    .as_deref()
                    .is_some_and(|answer| !answer.trim().is_empty())
        })
        .collect();
    let skipped_questions = answered.len().saturating_sub(MAX_CONVERSATION_QUESTIONS);
    let answered_questions = answered
        .into_iter()
        .skip(skipped_questions)
        .map(|question| ConversationAnswer {
            question_id: question.question_id.clone(),
            prompt: sanitize_text(&question.prompt, MAX_SUMMARY_FIELD_CHARS),
            answer: sanitize_text(
                question.answer.as_deref().unwrap_or_default(),
                MAX_ANSWER_CHARS,
            ),
        })
        .collect::<Vec<_>>();

    let plan_summary = summary.map(|summary| ConversationPlanSummary {
        digest: summary.digest.clone(),
        what: sanitize_text(&summary.what, MAX_SUMMARY_FIELD_CHARS),
        changes: summary
            .changes
            .iter()
            .take(MAX_SUMMARY_LIST_ITEMS)
            .map(|value| sanitize_text(value, MAX_SUMMARY_FIELD_CHARS))
            .filter(|value| !value.is_empty())
            .collect(),
        tools_to_install: summary
            .tools_to_install
            .iter()
            .take(MAX_SUMMARY_LIST_ITEMS)
            .map(|value| sanitize_text(value, MAX_SUMMARY_FIELD_CHARS))
            .filter(|value| !value.is_empty())
            .collect(),
        verification_summary: sanitize_text(&summary.verification_summary, MAX_SUMMARY_FIELD_CHARS),
        risk_summary: sanitize_text(&summary.risk_summary, MAX_SUMMARY_FIELD_CHARS),
        external_effects: summary
            .external_effects
            .iter()
            .take(MAX_SUMMARY_LIST_ITEMS)
            .map(|value| sanitize_text(value, MAX_SUMMARY_FIELD_CHARS))
            .filter(|value| !value.is_empty())
            .collect(),
        budget_summary: sanitize_text(&summary.budget_summary, MAX_SUMMARY_FIELD_CHARS),
    });

    let mut context = LeadConversationContext {
        messages: kept_reversed,
        answered_questions,
        plan_summary,
        omitted_messages,
        omitted_questions: skipped_questions,
        context_sha256: String::new(),
    };
    let canonical = serde_json::to_vec(&serde_json::json!({
        "messages": &context.messages,
        "answeredQuestions": &context.answered_questions,
        "planSummary": &context.plan_summary,
        "omittedMessages": context.omitted_messages,
        "omittedQuestions": context.omitted_questions,
    }))
    .unwrap_or_default();
    context.context_sha256 = sha256_hex(&canonical);
    context
}

impl LeadConversationContext {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
            && self.answered_questions.is_empty()
            && self.plan_summary.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy_charter::{LeadQuestionKind, LeadQuestionStatus};
    use crate::telemetry;

    fn message(id: &str, body: &str) -> IntakeMessageRecord {
        IntakeMessageRecord {
            id: id.into(),
            request_id: "request-1".into(),
            role: "operator".into(),
            body: body.into(),
            body_sha256: "0".repeat(64),
            idempotency_key: id.into(),
            created_at: "2026-12-23T00:00:00Z".into(),
            follow_up_request_id: None,
        }
    }

    fn question(id: &str, prompt: &str, answer: Option<&str>) -> LeadQuestion {
        LeadQuestion {
            question_id: id.into(),
            kind: LeadQuestionKind::FreeText,
            prompt: prompt.into(),
            options: Vec::new(),
            required: true,
            answer: answer.map(str::to_owned),
            status: if answer.is_some() {
                LeadQuestionStatus::Answered
            } else {
                LeadQuestionStatus::Asked
            },
        }
    }

    #[test]
    fn conversation_is_bounded_ordered_and_redacts_secrets() {
        telemetry::register_secret("registered-canary-secret-12345");
        let mut messages = (0..30)
            .map(|index| message(&format!("m-{index}"), &format!("note {index}")))
            .collect::<Vec<_>>();
        messages.push(message(
            "m-secret",
            "use registered-canary-secret-12345 and Bearer abc.def.ghi",
        ));
        let questions = vec![
            question("q-1", "unanswered?", None),
            question("q-2", "keep API stable?", Some("yes, keep it")),
        ];
        let context = build_conversation_context(&messages, &questions, None);
        assert_eq!(context.messages.len(), MAX_CONVERSATION_MESSAGES);
        assert_eq!(context.messages.last().unwrap().id, "m-secret");
        assert_eq!(context.messages.first().unwrap().id, "m-11");
        assert_eq!(context.omitted_messages, 11);
        assert!(context.messages.last().unwrap().body.contains("[REDACTED]"));
        assert!(
            !context
                .messages
                .last()
                .unwrap()
                .body
                .contains("abc.def.ghi")
        );
        assert_eq!(context.answered_questions.len(), 1);
        assert_eq!(context.answered_questions[0].question_id, "q-2");
        assert_eq!(context.context_sha256.len(), 64);
        assert!(!context.is_empty());
    }

    #[test]
    fn oversized_message_is_truncated_and_control_characters_are_removed() {
        let huge = format!("hello\u{0007}{}", "x".repeat(10_000));
        let context = build_conversation_context(&[message("m-1", &huge)], &[], None);
        assert_eq!(context.messages.len(), 1);
        assert!(context.messages[0].body.len() <= MAX_MESSAGE_CHARS);
        assert!(!context.messages[0].body.contains('\u{0007}'));
        assert!(context.messages[0].body.starts_with("hello"));
    }
}
