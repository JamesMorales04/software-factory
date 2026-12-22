//! Deterministic context handling and bounded read-only repository tools.
//!
//! The model never owns context, tool or authority policy. This module is a
//! pure/deterministic helper used by the Worker to:
//! - detect the 70% compaction threshold and prefer clearing old tool results;
//! - produce deterministic compact notes and a validated `HandoffSummary` after
//!   at most two consecutive compactions;
//! - define probes a fresh session must satisfy before continuing;
//! - rank the existing bounded source snapshot with a deterministic repo map;
//! - execute re-classified bounded read-only repository reads.
//!
//! Nothing here grants tool permission; Core's frozen grants and the Worker's
//! assignment policy remain authoritative.

use crate::agentic::{ContextPolicy, HandoffSummary};
use crate::lead::SpecCheck;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

pub const DEFAULT_COMPACT_AT_PERCENT: u8 = 70;
pub const READ_FILE_MAX_BYTES: usize = 16 * 1024;
pub const READ_FILE_MAX_LINES: usize = 120;
pub const LIST_DIR_MAX_ENTRIES: usize = 200;
pub const GREP_MAX_MATCHES: usize = 50;
pub const GREP_MAX_BYTES: usize = 8 * 1024;
pub const GREP_MAX_FILES: usize = 200;
pub const MAX_REPO_MAP_TERMS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextError {
    InvalidBudget,
    InvalidHandoff(String),
    InvalidPath(String),
    TooLarge(String),
    Io(String),
    ProbeFailed,
}

impl std::fmt::Display for ContextError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidBudget => formatter.write_str("context budget is invalid"),
            Self::InvalidHandoff(reason) => write!(formatter, "invalid handoff: {reason}"),
            Self::InvalidPath(path) => {
                write!(formatter, "path is outside the allowed context: {path}")
            }
            Self::TooLarge(what) => write!(formatter, "{what} exceeds the context bound"),
            Self::Io(error) => write!(formatter, "context read failed: {error}"),
            Self::ProbeFailed => formatter.write_str("handoff probe failed"),
        }
    }
}

impl std::error::Error for ContextError {}

/// Conservative token budget. Uses observed provider usage when available and
/// falls back to a byte estimate (4 bytes per token) with no optimistic
/// discounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBudget {
    pub compact_at_percent: u8,
    pub window_tokens: u64,
    pub observed_input_tokens: Option<u64>,
    pub fallback_bytes: usize,
}

impl ContextBudget {
    pub fn new(
        window_tokens: u64,
        observed_input_tokens: Option<u64>,
    ) -> Result<Self, ContextError> {
        if window_tokens == 0 || window_tokens > 10_000_000 {
            return Err(ContextError::InvalidBudget);
        }
        Ok(Self {
            compact_at_percent: DEFAULT_COMPACT_AT_PERCENT,
            window_tokens,
            observed_input_tokens,
            fallback_bytes: 0,
        })
    }

    pub fn with_policy(mut self, policy: ContextPolicy) -> Self {
        if (1..=100).contains(&policy.compact_at_percent) {
            self.compact_at_percent = policy.compact_at_percent;
        }
        self
    }

    pub fn with_fallback_bytes(mut self, bytes: usize) -> Self {
        self.fallback_bytes = bytes;
        self
    }

    pub fn estimated_tokens(&self) -> u64 {
        if let Some(tokens) = self.observed_input_tokens {
            return tokens;
        }
        let bytes = self.fallback_bytes as u64;
        bytes.div_ceil(4).max(1)
    }

    pub fn usage_percent(&self) -> u64 {
        self.estimated_tokens()
            .saturating_mul(100)
            .checked_div(self.window_tokens)
            .unwrap_or(100)
    }

    pub fn should_compact(&self) -> bool {
        self.usage_percent() >= u64::from(self.compact_at_percent)
    }
}

/// Deterministic ranking input for the bounded source context. It never adds
/// files outside the already authorized path filter.
pub fn rank_repo_paths(
    paths: &[String],
    objective: &str,
    checks: &[SpecCheck],
    prior_changed_paths: &[String],
    max_files: usize,
) -> Vec<String> {
    let terms = collect_terms(objective, checks);
    let changed: BTreeSet<&str> = prior_changed_paths.iter().map(String::as_str).collect();
    let mut scored: Vec<(u32, String)> = paths
        .iter()
        .map(|path| {
            let lower = path.to_ascii_lowercase();
            let mut score = 0_u32;
            if changed.contains(path.as_str()) {
                score = score.saturating_add(1_000);
            }
            for (index, term) in terms.iter().enumerate() {
                if lower.contains(term.as_str()) {
                    // Early objective/check terms matter slightly more.
                    score = score.saturating_add(100_u32.saturating_sub(index as u32 % 100));
                }
            }
            // Shallow entry points are more useful than deep generated files.
            let depth = path.matches('/').count() as u32;
            score = score.saturating_add(20_u32.saturating_sub(depth.min(20)));
            if lower.contains("readme")
                || lower.contains("manifest")
                || lower.contains("cargo.toml")
            {
                score = score.saturating_add(5);
            }
            (score, path.clone())
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored
        .into_iter()
        .take(max_files.max(1))
        .map(|(_, path)| path)
        .collect()
}

fn collect_terms(objective: &str, checks: &[SpecCheck]) -> Vec<String> {
    let mut text = String::new();
    text.push_str(objective);
    for check in checks {
        text.push(' ');
        text.push_str(&check.id);
        text.push(' ');
        text.push_str(&check.description);
        text.push(' ');
        text.push_str(&check.command.join(" "));
    }
    let mut seen = BTreeSet::new();
    let mut terms = Vec::new();
    for token in
        text.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
    {
        let token = token.to_ascii_lowercase();
        if token.len() < 3 || !seen.insert(token.clone()) {
            continue;
        }
        terms.push(token);
        if terms.len() >= MAX_REPO_MAP_TERMS {
            break;
        }
    }
    terms
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResultEntry {
    pub call_id: String,
    pub content: String,
    pub cleared: bool,
}

impl ToolResultEntry {
    pub fn new(call_id: &str, content: &str) -> Self {
        Self {
            call_id: call_id.into(),
            content: content.into(),
            cleared: false,
        }
    }
}

/// Deterministic facts supplied by Core/Worker. Compact notes and handoff
/// summaries are derived only from these values; model prose is never trusted
/// as durable evidence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextFacts {
    pub objective: String,
    pub acceptance_criteria: Vec<String>,
    pub constraints: Vec<String>,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub candidate_commit: Option<String>,
    pub candidate_tree: Option<String>,
    pub completed: Vec<String>,
    pub in_progress: Vec<String>,
    pub remaining: Vec<String>,
    pub decisions: Vec<String>,
    pub changed_files: Vec<String>,
    pub checks_run: Vec<String>,
    pub failed_attempts: Vec<String>,
    pub risks: Vec<String>,
    pub next_actions: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub facts: Vec<String>,
    pub hypotheses: Vec<String>,
    pub unverified: Vec<String>,
    pub budgets: Vec<String>,
}

impl ContextFacts {
    pub fn compact_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        push_note(&mut notes, "objective", &self.objective);
        push_list_note(&mut notes, "acceptance", &self.acceptance_criteria, 4);
        push_list_note(&mut notes, "constraints", &self.constraints, 4);
        push_note(&mut notes, "repository", &self.repo);
        push_note(&mut notes, "commit", &self.commit);
        if let Some(candidate) = &self.candidate_commit {
            push_note(&mut notes, "candidate_commit", candidate);
        }
        push_list_note(&mut notes, "completed", &self.completed, 6);
        push_list_note(&mut notes, "remaining", &self.remaining, 6);
        push_list_note(&mut notes, "decisions", &self.decisions, 6);
        push_list_note(&mut notes, "changed_files", &self.changed_files, 6);
        push_list_note(&mut notes, "checks_run", &self.checks_run, 6);
        push_list_note(&mut notes, "failed_attempts", &self.failed_attempts, 4);
        push_list_note(&mut notes, "risks", &self.risks, 4);
        push_list_note(&mut notes, "next_actions", &self.next_actions, 6);
        push_list_note(&mut notes, "evidence_refs", &self.evidence_refs, 6);
        push_list_note(&mut notes, "facts", &self.facts, 6);
        push_list_note(&mut notes, "unverified", &self.unverified, 4);
        push_list_note(&mut notes, "budgets", &self.budgets, 4);
        notes
    }

    pub fn handoff_summary(&self) -> Result<HandoffSummary, ContextError> {
        let summary = HandoffSummary {
            objective: self.objective.clone(),
            acceptance_criteria: self.acceptance_criteria.clone(),
            constraints: self.constraints.clone(),
            repo: self.repo.clone(),
            branch: self.branch.clone(),
            commit: self.commit.clone(),
            candidate_commit: self.candidate_commit.clone(),
            candidate_tree: self.candidate_tree.clone(),
            completed: self.completed.clone(),
            in_progress: self.in_progress.clone(),
            remaining: self.remaining.clone(),
            decisions: self.decisions.clone(),
            changed_files: self.changed_files.clone(),
            checks_run: self.checks_run.clone(),
            failed_attempts: self.failed_attempts.clone(),
            risks: self.risks.clone(),
            next_actions: self.next_actions.clone(),
            evidence_refs: self.evidence_refs.clone(),
            facts: self.facts.clone(),
            hypotheses: self.hypotheses.clone(),
            unverified: self.unverified.clone(),
            budgets: self.budgets.clone(),
        };
        summary.validate().map_err(ContextError::InvalidHandoff)?;
        Ok(summary)
    }
}

fn push_note(notes: &mut Vec<String>, label: &str, value: &str) {
    let bounded: String = value.trim().chars().take(400).collect();
    if !bounded.is_empty() {
        notes.push(format!("{label}: {bounded}"));
    }
}

fn push_list_note(notes: &mut Vec<String>, label: &str, values: &[String], limit: usize) {
    let bounded: Vec<String> = values
        .iter()
        .filter(|value| !value.trim().is_empty())
        .take(limit)
        .map(|value| value.trim().chars().take(240).collect())
        .collect();
    if !bounded.is_empty() {
        notes.push(format!("{label}: {}", bounded.join(" | ")));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextProbe {
    pub name: String,
    pub expected: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextStep {
    Keep,
    ClearToolResults(Vec<String>),
    Compact(Vec<String>),
    Handoff(Box<HandoffSummary>),
    Probe(Vec<ContextProbe>),
}

/// Pure state machine implementing the contract: clear tool results first,
/// compact at the threshold, and after at most N consecutive compactions emit
/// a validated handoff plus probes before a fresh session continues.
#[derive(Debug, Clone)]
pub struct ContextHandler {
    policy: ContextPolicy,
    consecutive_compactions: u8,
    pending_probes: Option<Vec<ContextProbe>>,
    facts: ContextFacts,
}

impl ContextHandler {
    pub fn new(policy: ContextPolicy, facts: ContextFacts) -> Self {
        Self {
            policy,
            consecutive_compactions: 0,
            pending_probes: None,
            facts,
        }
    }

    pub fn update_facts(&mut self, facts: ContextFacts) {
        self.facts = facts;
    }

    pub fn consecutive_compactions(&self) -> u8 {
        self.consecutive_compactions
    }

    pub fn pending_probes(&self) -> Option<&[ContextProbe]> {
        self.pending_probes.as_deref()
    }

    pub fn observe(
        &mut self,
        budget: &ContextBudget,
        tool_results: &mut [ToolResultEntry],
    ) -> Result<ContextStep, ContextError> {
        if !budget.should_compact() {
            return Ok(ContextStep::Keep);
        }
        // 1. Prefer clearing tool results over compaction.
        let to_clear: Vec<String> = tool_results
            .iter_mut()
            .filter(|entry| !entry.cleared)
            .map(|entry| {
                entry.cleared = true;
                entry.call_id.clone()
            })
            .collect();
        if !to_clear.is_empty() {
            return Ok(ContextStep::ClearToolResults(to_clear));
        }
        // 2. Bounded deterministic compaction.
        let max_compactions = if self.policy.max_consecutive_compactions == 0 {
            1
        } else {
            self.policy.max_consecutive_compactions
        };
        if self.consecutive_compactions < max_compactions {
            self.consecutive_compactions = self.consecutive_compactions.saturating_add(1);
            let notes = self.facts.compact_notes();
            if notes.is_empty() {
                return Err(ContextError::InvalidHandoff(
                    "compaction needs deterministic facts".into(),
                ));
            }
            return Ok(ContextStep::Compact(notes));
        }
        // 3. Audited handoff with deterministic probes.
        let summary = self.facts.handoff_summary()?;
        let probes = probes_for_handoff(&summary);
        self.pending_probes = Some(probes.clone());
        Ok(ContextStep::Handoff(Box::new(summary)))
    }

    /// Confirm the deterministic probes after a fresh session starts. A
    /// successful confirmation resets the consecutive-compaction budget; a
    /// failed or missing probe leaves the handoff requirement in place.
    pub fn confirm_probes(
        &mut self,
        require_probe: bool,
        probe_results: &[bool],
    ) -> Result<(), ContextError> {
        if !require_probe {
            self.pending_probes = None;
            self.consecutive_compactions = 0;
            return Ok(());
        }
        let Some(probes) = &self.pending_probes else {
            return Err(ContextError::ProbeFailed);
        };
        if probe_results.len() != probes.len() || probe_results.iter().any(|passed| !passed) {
            return Err(ContextError::ProbeFailed);
        }
        self.pending_probes = None;
        self.consecutive_compactions = 0;
        Ok(())
    }

    /// Serialize the pending probe list for deterministic validation by the
    /// fresh session. Core evidence is never replaced by the summary.
    pub fn probe_plan(&self, summary: &HandoffSummary) -> ContextStep {
        ContextStep::Probe(probes_for_handoff(summary))
    }
}

/// Deterministic probes for a handoff: the fresh session must re-read the
/// frozen commit and every referenced durable evidence identifier. The probe
/// itself is checked by the Worker against Core/Git facts, never model prose.
pub fn probes_for_handoff(summary: &HandoffSummary) -> Vec<ContextProbe> {
    let mut probes = vec![ContextProbe {
        name: "git_commit".into(),
        expected: summary.commit.clone(),
    }];
    if let Some(tree) = &summary.candidate_tree {
        probes.push(ContextProbe {
            name: "candidate_tree".into(),
            expected: tree.clone(),
        });
    }
    for reference in summary.evidence_refs.iter().take(8) {
        probes.push(ContextProbe {
            name: "evidence_ref".into(),
            expected: reference.clone(),
        });
    }
    probes
}

/// Bounded read-only result. Output is always untrusted evidence and carries
/// its own truncation flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadOnlyToolOutput {
    pub text: String,
    pub truncated: bool,
    pub untrusted: bool,
}

fn safe_relative(root: &Path, relative: &str) -> Result<PathBuf, ContextError> {
    if relative.trim().is_empty() || relative.contains('\0') || relative.len() > 512 {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let path = Path::new(relative);
    if path.is_absolute() {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(ContextError::InvalidPath(relative.into()));
        }
    }
    let lower = relative.to_ascii_lowercase();
    if lower.split('/').any(|part| {
        part == ".git"
            || part == ".env"
            || part.starts_with(".env.")
            || part == ".ssh"
            || part == ".aws"
            || part.ends_with(".pem")
            || part.ends_with(".key")
            || part.contains("secret")
            || part.contains("credential")
            || part.contains("password")
    }) {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let canonical_root = root
        .canonicalize()
        .map_err(|error| ContextError::Io(error.to_string()))?;
    let candidate = canonical_root.join(path);
    // Reject symlinks in any existing component by checking symlink_metadata.
    let mut current = canonical_root.clone();
    for component in path.components() {
        let Component::Normal(name) = component else {
            break;
        };
        current.push(name);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(ContextError::InvalidPath(relative.into()));
                }
            }
            Err(_) => break,
        }
    }
    if !candidate.starts_with(&canonical_root) {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    Ok(candidate)
}

pub fn read_file_bounded(
    root: &Path,
    relative: &str,
    max_lines: usize,
    max_bytes: usize,
) -> Result<ReadOnlyToolOutput, ContextError> {
    if !is_safe_relative_path(relative) {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let path = safe_relative(root, relative)?;
    let metadata =
        std::fs::symlink_metadata(&path).map_err(|error| ContextError::Io(error.to_string()))?;
    if !metadata.file_type().is_file() {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let bytes = std::fs::read(&path).map_err(|error| ContextError::Io(error.to_string()))?;
    let max_bytes = max_bytes.clamp(1, READ_FILE_MAX_BYTES);
    let max_lines = max_lines.clamp(1, READ_FILE_MAX_LINES);
    let mut truncated = bytes.len() > max_bytes;
    let slice = &bytes[..bytes.len().min(max_bytes)];
    let content = String::from_utf8_lossy(slice);
    if contains_sensitive_content(&content) {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let mut text = String::new();
    for (index, line) in content.lines().enumerate() {
        if index >= max_lines {
            truncated = true;
            break;
        }
        text.push_str(line);
        text.push('\n');
    }
    if truncated {
        text.push_str("[truncated]\n");
    }
    Ok(ReadOnlyToolOutput {
        text,
        truncated,
        untrusted: true,
    })
}

pub fn list_directory_bounded(
    root: &Path,
    relative: &str,
    max_entries: usize,
) -> Result<ReadOnlyToolOutput, ContextError> {
    if relative.is_empty() {
        let directory = root
            .canonicalize()
            .map_err(|error| ContextError::Io(error.to_string()))?;
        return list_directory_entries(&directory, max_entries);
    }
    if !is_safe_relative_path(relative) {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    let directory = safe_relative(root, relative)?;
    let metadata = std::fs::symlink_metadata(&directory)
        .map_err(|error| ContextError::Io(error.to_string()))?;
    if !metadata.file_type().is_dir() {
        return Err(ContextError::InvalidPath(relative.into()));
    }
    list_directory_entries(&directory, max_entries)
}

fn list_directory_entries(
    directory: &Path,
    max_entries: usize,
) -> Result<ReadOnlyToolOutput, ContextError> {
    let max_entries = max_entries.clamp(1, LIST_DIR_MAX_ENTRIES);
    let mut entries = Vec::new();
    for entry in
        std::fs::read_dir(directory).map_err(|error| ContextError::Io(error.to_string()))?
    {
        let entry = entry.map_err(|error| ContextError::Io(error.to_string()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if lower == ".git"
            || lower.starts_with(".env")
            || lower.contains("secret")
            || lower.contains("credential")
            || lower.contains("password")
        {
            continue;
        }
        let kind = entry.file_type().map(|file_type| {
            if file_type.is_dir() {
                "dir"
            } else if file_type.is_file() {
                "file"
            } else {
                "other"
            }
        });
        entries.push(format!("{} {name}", kind.unwrap_or("other")));
    }
    entries.sort();
    let truncated = entries.len() > max_entries;
    entries.truncate(max_entries);
    Ok(ReadOnlyToolOutput {
        text: entries.join("\n"),
        truncated,
        untrusted: true,
    })
}

pub fn grep_bounded(
    root: &Path,
    relative: &str,
    query: &str,
    max_matches: usize,
    max_bytes: usize,
) -> Result<ReadOnlyToolOutput, ContextError> {
    let query = query.trim();
    if query.is_empty() || query.len() > 200 {
        return Err(ContextError::InvalidPath("grep query".into()));
    }
    let max_matches = max_matches.clamp(1, GREP_MAX_MATCHES);
    let max_bytes = max_bytes.clamp(1, GREP_MAX_BYTES);
    let mut matches = Vec::new();
    let mut total_bytes = 0usize;
    let mut scanned_files = 0usize;
    let mut truncated = false;
    let start = if relative.is_empty() {
        root.canonicalize()
            .map_err(|error| ContextError::Io(error.to_string()))?
    } else {
        if !is_safe_relative_path(relative) {
            return Err(ContextError::InvalidPath(relative.into()));
        }
        safe_relative(root, relative)?
    };
    let mut stack = vec![start.clone()];
    while let Some(directory) = stack.pop() {
        if scanned_files >= GREP_MAX_FILES {
            truncated = true;
            break;
        }
        let mut entries: Vec<_> = std::fs::read_dir(&directory)
            .map_err(|error| ContextError::Io(error.to_string()))?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries.into_iter().rev() {
            let file_type = entry
                .file_type()
                .map_err(|error| ContextError::Io(error.to_string()))?;
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if lower == ".git"
                || lower.starts_with(".env")
                || lower.contains("secret")
                || lower.contains("credential")
                || lower.contains("password")
            {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
                continue;
            }
            if !file_type.is_file() || scanned_files >= GREP_MAX_FILES {
                continue;
            }
            scanned_files += 1;
            let metadata = entry
                .metadata()
                .map_err(|error| ContextError::Io(error.to_string()))?;
            if metadata.len() > READ_FILE_MAX_BYTES as u64 {
                continue;
            }
            let entry_path = entry.path();
            let Ok(bytes) = std::fs::read(&entry_path) else {
                continue;
            };
            let content = String::from_utf8_lossy(&bytes);
            if contains_sensitive_content(&content) {
                continue;
            }
            let display = entry_path
                .strip_prefix(&start)
                .unwrap_or(&entry_path)
                .to_string_lossy()
                .into_owned();
            for (line_number, line) in content.lines().enumerate() {
                if !line.contains(query) {
                    continue;
                }
                let rendered = format!(
                    "{display}:{}:{}",
                    line_number + 1,
                    line.chars().take(240).collect::<String>()
                );
                total_bytes = total_bytes.saturating_add(rendered.len() + 1);
                if matches.len() >= max_matches || total_bytes > max_bytes {
                    truncated = true;
                    break;
                }
                matches.push(rendered);
            }
            if truncated {
                break;
            }
        }
        if truncated {
            break;
        }
    }
    let mut text = matches.join("\n");
    if truncated {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("[truncated]\n");
    }
    Ok(ReadOnlyToolOutput {
        text,
        truncated,
        untrusted: true,
    })
}

fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn contains_sensitive_content(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    [
        "api_key",
        "apikey",
        "api_token",
        "github_token",
        "gh_token",
        "token=",
        "token:",
        "secret",
        "password",
        "private_key",
        "authorization:",
        "bearer ",
        "-----begin ",
        "access_token",
        "client_secret",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "akia",
        "eyjhbgci",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lead::CheckKind;

    fn facts() -> ContextFacts {
        ContextFacts {
            objective: "Implement bounded context handling for the Worker.".into(),
            acceptance_criteria: vec!["tests pass".into()],
            repo: "/tmp/repo".into(),
            branch: "main".into(),
            commit: "a".repeat(40),
            candidate_commit: Some("b".repeat(40)),
            candidate_tree: Some("c".repeat(40)),
            changed_files: vec!["src/context.rs".into()],
            checks_run: vec!["test".into()],
            next_actions: vec!["rerun frozen checks".into()],
            evidence_refs: vec!["check:test:sha256".into()],
            ..Default::default()
        }
    }

    fn check(id: &str, description: &str) -> SpecCheck {
        SpecCheck {
            id: id.into(),
            kind: CheckKind::Test,
            description: description.into(),
            command: vec!["cargo".into(), "test".into()],
            expect_exit: 0,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    #[test]
    fn budget_triggers_at_seventy_percent_and_prefers_observed_usage() {
        let budget = ContextBudget::new(1_000, Some(699)).unwrap();
        assert!(!budget.should_compact());
        let budget = ContextBudget::new(1_000, Some(700)).unwrap();
        assert!(budget.should_compact());
        let estimated = ContextBudget::new(1_000, None)
            .unwrap()
            .with_fallback_bytes(2_800);
        assert_eq!(estimated.estimated_tokens(), 700);
        assert!(estimated.should_compact());
        assert!(ContextBudget::new(0, None).is_err());
    }

    #[test]
    fn handler_clears_tool_results_then_compacts_then_hands_off_with_probes() {
        let budget = ContextBudget::new(1_000, Some(900)).unwrap();
        let mut handler = ContextHandler::new(ContextPolicy::default(), facts());
        let mut tool_results = vec![ToolResultEntry::new("call-1", "output")];
        assert_eq!(
            handler.observe(&budget, &mut tool_results).unwrap(),
            ContextStep::ClearToolResults(vec!["call-1".into()])
        );
        assert!(tool_results[0].cleared);
        let first = handler.observe(&budget, &mut tool_results).unwrap();
        assert!(matches!(first, ContextStep::Compact(notes) if !notes.is_empty()));
        let second = handler.observe(&budget, &mut tool_results).unwrap();
        assert!(matches!(second, ContextStep::Compact(_)));
        let third = handler.observe(&budget, &mut tool_results).unwrap();
        let ContextStep::Handoff(summary) = third else {
            panic!("expected handoff, got {third:?}");
        };
        assert_eq!(summary.objective, facts().objective);
        let probes = handler.pending_probes().unwrap().to_vec();
        assert!(probes.iter().any(|probe| probe.name == "git_commit"));
        assert!(
            probes
                .iter()
                .any(|probe| probe.name == "evidence_ref" && probe.expected == "check:test:sha256")
        );
        assert_eq!(
            handler.confirm_probes(true, &[true; 1]),
            Err(ContextError::ProbeFailed)
        );
        let results = vec![true; probes.len()];
        handler.confirm_probes(true, &results).unwrap();
        assert_eq!(handler.consecutive_compactions(), 0);
    }

    #[test]
    fn handoff_requires_deterministic_next_action_and_evidence() {
        let budget = ContextBudget::new(1_000, Some(900)).unwrap();
        let mut broken = facts();
        broken.evidence_refs.clear();
        let mut handler = ContextHandler::new(ContextPolicy::default(), broken);
        let mut no_tools = Vec::new();
        let _ = handler.observe(&budget, &mut no_tools).unwrap();
        let _ = handler.observe(&budget, &mut no_tools).unwrap();
        let error = handler.observe(&budget, &mut no_tools).unwrap_err();
        assert!(matches!(error, ContextError::InvalidHandoff(_)));
    }

    #[test]
    fn repo_map_ranks_changed_and_objective_relevant_paths_deterministically() {
        let paths = vec![
            "docs/guide.md".to_string(),
            "src/context.rs".to_string(),
            "src/unrelated.rs".to_string(),
            "src/context_tests.rs".to_string(),
        ];
        let ranked = rank_repo_paths(
            &paths,
            "context handler",
            &[check("context", "context tests pass")],
            &["src/context_tests.rs".into()],
            3,
        );
        assert_eq!(ranked[0], "src/context_tests.rs");
        assert!(ranked.contains(&"src/context.rs".to_string()));
        assert!(!ranked.contains(&"src/unrelated.rs".to_string()));
        assert_eq!(ranked.len(), 3);
    }

    #[test]
    fn read_only_tools_are_bounded_and_reject_traversal_and_sensitive_paths() {
        let root =
            std::env::temp_dir().join(format!("factory-context-tools-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn main() {}\nlet token=1;\n").unwrap();
        std::fs::write(root.join("src/secret.txt"), "token=abc\n").unwrap();
        std::fs::write(root.join("src/notes.txt"), "alpha\nbeta\nalpha beta\n").unwrap();
        assert!(read_file_bounded(&root, "../etc/passwd", 10, 100).is_err());
        assert!(read_file_bounded(&root, "src/secret.txt", 10, 100).is_err());
        assert!(read_file_bounded(&root, "src/lib.rs", 10, 100).is_err());
        let output = read_file_bounded(&root, "src/notes.txt", 2, 100).unwrap();
        assert!(output.untrusted);
        assert!(output.truncated);
        let listing = list_directory_bounded(&root, "src", 10).unwrap();
        assert!(listing.text.contains("notes.txt"));
        assert!(!listing.text.contains("secret"));
        let grep = grep_bounded(&root, "src", "alpha", 10, 100).unwrap();
        assert!(grep.text.contains("notes.txt:1:alpha"));
        assert!(grep.text.contains("notes.txt:3:alpha beta"));
        let missing = read_file_bounded(&root, "src/absent.txt", 10, 100).unwrap_err();
        assert!(matches!(missing, ContextError::Io(_)));
        let _ = std::fs::remove_dir_all(root);
    }
}
