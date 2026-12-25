//! Tool-free provider output extraction.
//!
//! The provider returns only a bounded JSON file patch. It cannot execute a
//! tool in this mode; the trusted Worker validates paths/content and asks the
//! Supervisor to apply the patch to the exact Attempt worktree.

use serde::Deserialize;
use serde_json::Value;

use crate::{
    lead::{SpecCheck, is_safe_relative_path},
    workspace::path_covered,
};

pub const MAX_FILES: usize = 64;
pub const MAX_FILE_BYTES: usize = 256 * 1024;
pub const MAX_TOTAL_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPatch {
    #[serde(default)]
    pub files: Vec<PatchFile>,
    #[serde(default)]
    pub commands: Vec<ProviderCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderCommand {
    pub argv: Vec<String>,
    #[serde(default = "default_command_timeout")]
    pub timeout_secs: u64,
}

fn default_command_timeout() -> u64 {
    60
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPlan {
    pub files: Vec<PatchFile>,
    pub commands: Vec<ProviderCommand>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProviderAction {
    ToolRequest {
        call_id: String,
        tool: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        content: String,
        #[serde(default)]
        argv: Vec<String>,
        #[serde(default = "default_command_timeout")]
        timeout_secs: u64,
        #[serde(default)]
        query: String,
        #[serde(default)]
        edits: Vec<crate::tool_registry::PatchEdit>,
        #[serde(default)]
        from: String,
        #[serde(default)]
        to: String,
        #[serde(default)]
        arguments: Box<Value>,
    },
    Final {
        #[serde(default)]
        files: Vec<PatchFile>,
        #[serde(default)]
        explanation: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub known: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PatchError {
    #[error("provider message is not an object")]
    MessageShape,
    #[error("provider message contains a non-text part: {0}")]
    NonTextPart(String),
    #[error("provider message has no text output")]
    MissingText,
    #[error("provider output is not a JSON patch: {0}")]
    InvalidJson(String),
    #[error("provider patch has no files or exceeds the file bound")]
    FileCount,
    #[error("provider file path is unsafe or outside the allowed scope: {0}")]
    Path(String),
    #[error("provider patch has duplicate paths")]
    DuplicatePath,
    #[error("provider file exceeds the content bound")]
    FileSize,
    #[error("provider patch exceeds the total content bound")]
    TotalSize,
    #[error("provider plan contains too many commands")]
    TooManyCommands,
    #[error("provider plan contains an invalid command")]
    InvalidCommand,
}

pub fn extract_patch(
    message: &Value,
    allowed_paths: &[String],
) -> Result<Vec<PatchFile>, PatchError> {
    Ok(extract_plan(message, allowed_paths)?.files)
}

pub fn extract_plan(message: &Value, allowed_paths: &[String]) -> Result<ProviderPlan, PatchError> {
    let parts = message
        .get("parts")
        .and_then(Value::as_array)
        .ok_or(PatchError::MessageShape)?;
    let mut text = String::new();
    for part in parts {
        let kind = part
            .get("type")
            .and_then(Value::as_str)
            .ok_or(PatchError::MessageShape)?;
        match kind {
            "text" => {
                let value = part
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or(PatchError::MessageShape)?;
                text.push_str(value);
            }
            "step-start" | "step-finish" => {}
            other if other.contains("tool") => {
                return Err(PatchError::NonTextPart(other.into()));
            }
            _ => {}
        }
    }
    if text.trim().is_empty() {
        return Err(PatchError::MissingText);
    }
    let text = extract_single_json_object(&text)?;
    let patch: ProviderPatch =
        serde_json::from_str(text).map_err(|error| PatchError::InvalidJson(error.to_string()))?;
    validate_patch(patch, allowed_paths)
}

pub fn command_matches_frozen_check(argv: &[String], checks: &[SpecCheck]) -> bool {
    checks.iter().any(|check| check.command == argv)
}

pub fn extract_action(message: &Value) -> Result<ProviderAction, PatchError> {
    let text = message_text(message)?;
    extract_action_text(&text)
}

pub fn extract_action_text(text: &str) -> Result<ProviderAction, PatchError> {
    let text = extract_single_json_object(text)?;
    serde_json::from_str(text).map_err(|error| PatchError::InvalidJson(error.to_string()))
}

/// Extract exactly one JSON object from a model text response. Real providers
/// sometimes wrap the requested object in a short preamble, a Markdown fence
/// or trailing commentary even when the protocol says "JSON only". Security is
/// enforced on the parsed action/patch itself (schema, allowed paths, tool
/// allowlist and frozen checks), so tolerate bounded surrounding prose while
/// still rejecting absent, malformed or ambiguous (multiple-object) output.
fn extract_single_json_object(text: &str) -> Result<&str, PatchError> {
    let bytes = text.as_bytes();
    let mut objects = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'{'
            && let Some(end) = matching_object_end(bytes, index)
        {
            let candidate = &text[index..=end];
            if serde_json::from_str::<Value>(candidate).is_ok() {
                objects.push(candidate);
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
    match objects.len() {
        1 => Ok(objects[0]),
        0 => {
            let trimmed = strip_fence(text.trim());
            let detail = serde_json::from_str::<Value>(trimmed)
                .err()
                .map(|error| error.to_string())
                .unwrap_or_else(|| "expected one JSON object".into());
            Err(PatchError::InvalidJson(detail))
        }
        _ => Err(PatchError::InvalidJson(
            "multiple top-level JSON objects; return exactly one object".into(),
        )),
    }
}

fn matching_object_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(index);
                    }
                }
                _ => {}
            }
        }
        index += 1;
    }
    None
}

fn message_text(message: &Value) -> Result<String, PatchError> {
    let parts = message
        .get("parts")
        .and_then(Value::as_array)
        .ok_or(PatchError::MessageShape)?;
    for part in parts {
        let kind = part
            .get("type")
            .and_then(Value::as_str)
            .ok_or(PatchError::MessageShape)?;
        if kind.contains("tool") {
            return Err(PatchError::NonTextPart(kind.into()));
        }
    }
    let text = parts
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<String>();
    if text.trim().is_empty() {
        return Err(PatchError::MissingText);
    }
    Ok(text)
}

pub fn extract_usage(message: &Value) -> ProviderUsage {
    let info = message.get("info").unwrap_or(&Value::Null);
    let tokens = info.get("tokens").unwrap_or(&Value::Null);
    let input = tokens.get("input").and_then(Value::as_u64).unwrap_or(0);
    let output = tokens.get("output").and_then(Value::as_u64).unwrap_or(0);
    let total = tokens
        .get("total")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| input.saturating_add(output));
    let cost = info
        .get("cost")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
        .unwrap_or(0.0);
    let known = info.get("tokens").is_some() && info.get("cost").is_some();
    ProviderUsage {
        input_tokens: input,
        output_tokens: output,
        total_tokens: total,
        cost_micros: (cost * 1_000_000.0).round().min(u64::MAX as f64) as u64,
        known,
    }
}

fn validate_patch(
    patch: ProviderPatch,
    allowed_paths: &[String],
) -> Result<ProviderPlan, PatchError> {
    if patch.files.is_empty() || patch.files.len() > MAX_FILES {
        return Err(PatchError::FileCount);
    }
    if patch.commands.len() > 8 {
        return Err(PatchError::TooManyCommands);
    }
    for command in &patch.commands {
        if command.argv.is_empty()
            || command.argv.len() > 64
            || command
                .argv
                .iter()
                .any(|value| value.len() > 4096 || value.contains('\0'))
            || command.argv.iter().map(String::len).sum::<usize>() > 16 * 1024
            || command.timeout_secs == 0
            || command.timeout_secs > 300
        {
            return Err(PatchError::InvalidCommand);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0usize;
    for file in &patch.files {
        if file.path.is_empty()
            || !is_safe_relative_path(&file.path)
            || !path_covered(&file.path, allowed_paths)
        {
            return Err(PatchError::Path(file.path.clone()));
        }
        if !seen.insert(file.path.clone()) {
            return Err(PatchError::DuplicatePath);
        }
        if file.content.len() > MAX_FILE_BYTES {
            return Err(PatchError::FileSize);
        }
        total = total.saturating_add(file.content.len());
    }
    if total > MAX_TOTAL_BYTES {
        return Err(PatchError::TotalSize);
    }
    Ok(ProviderPlan {
        files: patch.files,
        commands: patch.commands,
    })
}

fn strip_fence(text: &str) -> &str {
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .unwrap_or(text);
    text.strip_suffix("```").unwrap_or(text).trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(text: &str) -> Value {
        json!({"info":{"id":"msg","role":"assistant","tokens":{"input":10,"output":20,"total":30},"cost":0.0001},"parts":[{"type":"text","text":text}]})
    }

    #[test]
    fn extracts_a_bounded_text_patch_and_usage() {
        let files = extract_patch(
            &message("```json\n{\"files\":[{\"path\":\"src/a.txt\",\"content\":\"a\"}]}\n```"),
            &["src".into()],
        )
        .unwrap();
        assert_eq!(
            files,
            vec![PatchFile {
                path: "src/a.txt".into(),
                content: "a".into()
            }]
        );
        let usage = extract_usage(&message(""));
        assert!(usage.known);
        assert_eq!(usage.total_tokens, 30);
        assert_eq!(usage.cost_micros, 100);
    }

    #[test]
    fn extracts_bounded_commands_and_rejects_malformed_ones() {
        let plan = message(
            "{\"files\":[{\"path\":\"src/a\",\"content\":\"a\"}],\"commands\":[{\"argv\":[\"cargo\",\"test\"],\"timeout_secs\":30}]}",
        );
        let extracted = extract_plan(&plan, &["src".into()]).unwrap();
        assert_eq!(extracted.commands.len(), 1);
        assert_eq!(extracted.commands[0].argv, vec!["cargo", "test"]);
        let bad = message(
            "{\"files\":[{\"path\":\"src/a\",\"content\":\"a\"}],\"commands\":[{\"argv\":[],\"timeout_secs\":30}]}",
        );
        assert_eq!(
            extract_plan(&bad, &["src".into()]),
            Err(PatchError::InvalidCommand)
        );
    }

    #[test]
    fn parses_tool_requests_and_final_actions() {
        let tool = message(
            "{\"type\":\"tool_request\",\"call_id\":\"call-1\",\"tool\":\"run_command\",\"argv\":[\"cargo\",\"test\"],\"timeout_secs\":30}",
        );
        assert_eq!(
            extract_action(&tool).unwrap(),
            ProviderAction::ToolRequest {
                call_id: "call-1".into(),
                tool: "run_command".into(),
                path: String::new(),
                content: String::new(),
                argv: vec!["cargo".into(), "test".into()],
                timeout_secs: 30,
                query: String::new(),
                edits: Vec::new(),
                from: String::new(),
                to: String::new(),
                arguments: Box::new(Value::Null),
            }
        );
        let final_action =
            message("{\"type\":\"final\",\"files\":[{\"path\":\"src/a\",\"content\":\"a\"}]}");
        assert!(matches!(
            extract_action(&final_action).unwrap(),
            ProviderAction::Final { files, .. } if files.len() == 1
        ));
        let patch = message(
            "{\"type\":\"tool_request\",\"call_id\":\"call-2\",\"tool\":\"patch_file\",\"path\":\"src/a\",\"edits\":[{\"old_text\":\"old\",\"new_text\":\"new\"}]}",
        );
        assert!(matches!(
            extract_action(&patch).unwrap(),
            ProviderAction::ToolRequest { tool, edits, .. }
                if tool == "patch_file"
                    && edits
                        == vec![crate::tool_registry::PatchEdit {
                            old_text: "old".into(),
                            new_text: "new".into()
                        }]
        ));
        let rename = message(
            "{\"type\":\"tool_request\",\"call_id\":\"call-3\",\"tool\":\"rename_file\",\"from\":\"src/a\",\"to\":\"src/b\"}",
        );
        assert!(matches!(
            extract_action(&rename).unwrap(),
            ProviderAction::ToolRequest { tool, from, to, .. }
                if tool == "rename_file" && from == "src/a" && to == "src/b"
        ));
    }

    #[test]
    fn provider_commands_require_an_exact_frozen_check_match() {
        let checks = vec![SpecCheck {
            id: "functional".into(),
            kind: "functional".into(),
            tags: Vec::new(),
            description: "functional".into(),
            command: vec!["cargo".into(), "test".into()],
            expect_exit: 0,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }];
        assert!(command_matches_frozen_check(
            &["cargo".into(), "test".into()],
            &checks
        ));
        assert!(!command_matches_frozen_check(
            &["cargo".into(), "test".into(), "--all".into()],
            &checks
        ));
        assert!(!command_matches_frozen_check(&["sh".into()], &checks));
    }

    #[test]
    fn rejects_tool_parts_out_of_scope_paths_and_duplicates() {
        let tool = json!({"info":{"id":"msg"},"parts":[{"type":"tool","tool":"shell"}]});
        assert!(matches!(
            extract_patch(&tool, &["src".into()]),
            Err(PatchError::NonTextPart(_))
        ));
        let out = message("{\"files\":[{\"path\":\"../escape\",\"content\":\"x\"}]}");
        assert!(matches!(
            extract_patch(&out, &["src".into()]),
            Err(PatchError::Path(_))
        ));
        let duplicate = message(
            "{\"files\":[{\"path\":\"src/a\",\"content\":\"a\"},{\"path\":\"src/a\",\"content\":\"b\"}]}",
        );
        assert_eq!(
            extract_patch(&duplicate, &["src".into()]),
            Err(PatchError::DuplicatePath)
        );
    }

    #[test]
    fn extracts_action_ignoring_bounded_preamble_fence_and_trailing_prose() {
        let text = "Here is the authorized tool request:\n```json\n{\"type\":\"tool_request\",\"call_id\":\"c1\",\"tool\":\"write_file\",\"path\":\"src/lib.rs\",\"content\":\"pub fn x() {}\"}\n```\nThis updates the pricing fix.";
        let action = extract_action_text(text).expect("prose around one JSON object is tolerated");
        match action {
            ProviderAction::ToolRequest {
                call_id,
                tool,
                path,
                ..
            } => {
                assert_eq!(call_id, "c1");
                assert_eq!(tool, "write_file");
                assert_eq!(path, "src/lib.rs");
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn extracts_action_with_trailing_prose_after_json() {
        let text = "{\"type\":\"final\",\"files\":[],\"explanation\":\"done\"} All checks pass.";
        let action =
            extract_action_text(text).expect("trailing prose is tolerated after one object");
        assert!(matches!(action, ProviderAction::Final { .. }));
    }

    #[test]
    fn rejects_multiple_json_objects_in_one_action_response() {
        let text = "{\"type\":\"final\",\"files\":[],\"explanation\":\"one\"} {\"type\":\"final\",\"files\":[],\"explanation\":\"two\"}";
        let error = extract_action_text(text).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("multiple top-level JSON objects"),
            "{error}"
        );
    }
}
