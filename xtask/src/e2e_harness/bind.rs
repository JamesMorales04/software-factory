//! Pre-run binding for the real generation-2 recovery scenario.
//!
//! Mirrors `scripts/e2e/real-recovery-bind.py`: it creates the disposable
//! project configuration, the canonical execution profile and the project
//! execution-policy grant through existing Core APIs. It never calls a model,
//! never creates a subscription admission and never reads the Core database.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::common::{
    Result, ensure_dir, now_utc, read_json, set_mode, tail, validate_recovery_project,
};
use super::http::ApiClient;

pub const PROJECT_ALLOWED_PATHS: &[&str] = &["src"];
pub const PROJECT_CAPABILITIES: &[&str] = &["repository-edit", "generic-toolchain"];
pub const PROJECT_QUALITY_PROFILE: &str = "generic";
pub const DEFAULT_REASONING_NOTE: &str =
    "the canonical deterministic profile; no turns, attempts, cumulative tokens or monetary cap";
pub const DEFAULT_PROVIDER: &str = "opencode-go";
pub const DEFAULT_MODEL: &str = "deepseek-v4.1-flash";
pub const DEFAULT_IDEMPOTENCY_KEY: &str = "real-recovery-bind";

#[derive(Debug, Clone)]
pub struct BindOptions {
    pub plan: bool,
    pub core_api: Option<String>,
    pub operator_token_file: Option<PathBuf>,
    pub project_id: Option<String>,
    pub project_repository: Option<String>,
    pub compose_project: String,
    pub git_dir: Option<String>,
    pub core_database: Option<String>,
    pub output: Option<PathBuf>,
    pub profile_name: Option<String>,
    pub provider: String,
    pub model: String,
    pub idempotency_key: String,
    pub confirm_disposable_project: bool,
}

impl BindOptions {
    pub fn from_flags(args: &[String]) -> Result<Self> {
        let mut plan = false;
        let mut apply = false;
        let mut core_api = None;
        let mut operator_token_file = None;
        let mut project_id = None;
        let mut project_repository = None;
        let mut compose_project = None;
        let mut git_dir = None;
        let mut core_database = None;
        let mut output = None;
        let mut profile_name = None;
        let mut provider = DEFAULT_PROVIDER.to_string();
        let mut model = DEFAULT_MODEL.to_string();
        let mut idempotency_key = DEFAULT_IDEMPOTENCY_KEY.to_string();
        let mut confirm_disposable_project = false;
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--plan" => plan = true,
                "--apply" => apply = true,
                "--core-api" => core_api = Some(value(args, &mut index, "--core-api")?),
                "--operator-token-file" => {
                    operator_token_file = Some(PathBuf::from(value(
                        args,
                        &mut index,
                        "--operator-token-file",
                    )?))
                }
                "--project-id" => project_id = Some(value(args, &mut index, "--project-id")?),
                "--project-repository" => {
                    project_repository = Some(value(args, &mut index, "--project-repository")?)
                }
                "--compose-project" => {
                    compose_project = Some(value(args, &mut index, "--compose-project")?)
                }
                "--git-dir" => git_dir = Some(value(args, &mut index, "--git-dir")?),
                "--core-database" => {
                    core_database = Some(value(args, &mut index, "--core-database")?)
                }
                "--output" => output = Some(PathBuf::from(value(args, &mut index, "--output")?)),
                "--profile-name" => profile_name = Some(value(args, &mut index, "--profile-name")?),
                "--provider" => provider = value(args, &mut index, "--provider")?,
                "--model" => model = value(args, &mut index, "--model")?,
                "--idempotency-key" => {
                    idempotency_key = value(args, &mut index, "--idempotency-key")?
                }
                "--confirm-disposable-project" => confirm_disposable_project = true,
                other => return Err(format!("unknown option: {other:?}")),
            }
            index += 1;
        }
        if plan == apply {
            return Err("exactly one of --plan or --apply is required".into());
        }
        let compose_project =
            compose_project.ok_or_else(|| "missing --compose-project".to_string())?;
        validate_recovery_project(&compose_project)?;
        if project_id.is_some() {
            return Err(
                "--project-id cannot be proven disposable; use --project-repository so Core \
                 creates or reuses the recovery project"
                    .into(),
            );
        }
        let project_repository =
            project_repository.ok_or_else(|| "--project-repository is required".to_string())?;
        let lower_repository = project_repository.to_ascii_lowercase();
        if lower_repository.contains("software-factory") || lower_repository.contains("uat") {
            return Err("refusing a product/UAT repository for the recovery binding".into());
        }
        let fixture_repository = lower_repository.starts_with("http://git-fixture:")
            || lower_repository.starts_with("http://127.0.0.1:")
            || lower_repository.starts_with("http://localhost:");
        if !fixture_repository && !confirm_disposable_project {
            return Err("the repository is not the local Git fixture; pass \
                 --confirm-disposable-project after verifying it is disposable"
                .into());
        }
        if profile_name.is_none() {
            profile_name = Some(format!("Real recovery {compose_project}"));
        }
        Ok(Self {
            plan,
            core_api,
            operator_token_file,
            project_id,
            project_repository: Some(project_repository),
            compose_project,
            git_dir,
            core_database,
            output,
            profile_name,
            provider,
            model,
            idempotency_key,
            confirm_disposable_project,
        })
    }
}

fn value(args: &[String], index: &mut usize, name: &str) -> Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{name} requires a value"))
}

pub fn canonical_profile(name: &str, description: &str, provider: &str, model: &str) -> Value {
    // Routes come only from `agents.routes`; an execution profile is
    // policy-only and carries no `roles`, `semanticReviewer` or route fields.
    let _ = (provider, model);
    json!({
        "name": name,
        "description": description,
        "category": "BALANCED",
        "review_policy": {
            "minimumMode": "COMBINED",
            "requiredSpecializations": [],
        },
        "operations": {
            "modelRequestTimeoutSecs": 300,
            "toolCallTimeoutSecs": 600,
            "maxRequestBytes": 2_097_152,
            "maxResponseBytes": 2_097_152,
            "maxGenerationTokens": 32_768,
            "maxInFlightOperations": 2,
        },
        "progress": {
            "diagnoseAfterStagnantCheckpoints": 2,
            "escalateAfterUnsuccessfulReplans": 1,
            "observationTimeoutSecs": 300,
        },
        "auto_start": {"enabled": false, "risk_classes": []},
    })
}

pub fn profile_mismatches(profile: &Value, provider: &str, model: &str) -> Vec<String> {
    let expected = canonical_profile("", "", provider, model);
    let expected_review_policy = json!({
        "minimumMode": "COMBINED",
        "requiredSpecializations": [],
    });
    let observed = json!({
        "category": profile.get("category").cloned().unwrap_or(Value::Null),
        "reviewPolicy": observed_review_policy(profile),
        "operations": observed_operations(profile),
        "progress": observed_progress(profile),
        "autoStart": observed_auto_start(profile),
    });
    let expected = json!({
        "category": expected.get("category").cloned().unwrap_or(Value::Null),
        "reviewPolicy": expected_review_policy,
        "operations": expected.get("operations").cloned().unwrap_or(Value::Null),
        "progress": expected.get("progress").cloned().unwrap_or(Value::Null),
        "autoStart": {"enabled": false, "riskClasses": []},
    });
    let mut problems = Vec::new();
    for field in [
        "category",
        "reviewPolicy",
        "operations",
        "progress",
        "autoStart",
    ] {
        if observed.get(field) != expected.get(field) {
            problems.push(field.to_string());
        }
    }
    for legacy in ["roles", "semanticReviewer", "semantic_reviewer"] {
        if profile.get(legacy).is_some() {
            problems.push(legacy.to_string());
        }
    }
    if profile.get("executable").and_then(Value::as_bool) != Some(true) {
        problems.push("executable".into());
    }
    problems
}

fn observed_review_policy(profile: &Value) -> Value {
    let Some(policy) = profile.get("reviewPolicy").and_then(Value::as_object) else {
        return Value::Null;
    };
    json!({
        "minimumMode": policy.get("minimumMode").cloned().unwrap_or(Value::Null),
        "requiredSpecializations": policy
            .get("requiredSpecializations")
            .cloned()
            .unwrap_or(Value::Null),
    })
}

fn observed_operations(profile: &Value) -> Value {
    let operations = profile
        .get("operations")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut observed = serde_json::Map::new();
    for key in [
        "modelRequestTimeoutSecs",
        "toolCallTimeoutSecs",
        "maxRequestBytes",
        "maxResponseBytes",
        "maxGenerationTokens",
        "maxInFlightOperations",
    ] {
        observed.insert(
            key.to_string(),
            operations.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(observed)
}

fn observed_progress(profile: &Value) -> Value {
    let progress = profile
        .get("progress")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut observed = serde_json::Map::new();
    for key in [
        "diagnoseAfterStagnantCheckpoints",
        "escalateAfterUnsuccessfulReplans",
        "observationTimeoutSecs",
    ] {
        observed.insert(
            key.to_string(),
            progress.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(observed)
}

fn observed_auto_start(profile: &Value) -> Value {
    let auto = profile
        .get("autoStart")
        .or_else(|| profile.get("auto_start"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let risk = auto
        .get("riskClasses")
        .or_else(|| auto.get("risk_classes"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({"enabled": auto.get("enabled").cloned().unwrap_or(Value::Null), "riskClasses": risk})
}

fn same_list(value: Option<&Value>, expected: &[&str]) -> bool {
    let Some(Value::Array(items)) = value else {
        return false;
    };
    let mut observed = items
        .iter()
        .map(|item| item.as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>();
    let mut expected = expected
        .iter()
        .map(|item| item.to_string())
        .collect::<Vec<_>>();
    observed.sort();
    expected.sort();
    observed == expected
}

fn config_is_bound(config: &Value) -> bool {
    config.get("active").and_then(Value::as_bool) == Some(true)
        && same_list(config.get("allowedPaths"), PROJECT_ALLOWED_PATHS)
        && same_list(config.get("capabilities"), PROJECT_CAPABILITIES)
        && config.get("qualityProfile").and_then(Value::as_str) == Some(PROJECT_QUALITY_PROFILE)
}

fn config_payload(config: &Value) -> Result<Value> {
    let revision = config
        .get("revision")
        .and_then(Value::as_i64)
        .filter(|revision| *revision > 0)
        .ok_or_else(|| "project config has no usable revision".to_string())?;
    Ok(json!({
        "expectedRevision": revision,
        "allowedPaths": PROJECT_ALLOWED_PATHS,
        "capabilities": PROJECT_CAPABILITIES,
        "qualityProfile": PROJECT_QUALITY_PROFILE,
        "active": true,
    }))
}

fn find_profile(api: &ApiClient, name: &str) -> Result<Option<Value>> {
    let listing = api.get("/execution-profiles")?;
    let profiles = listing
        .get("profiles")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| listing.as_array().cloned())
        .unwrap_or_default();
    let matches = profiles
        .iter()
        .filter(|row| row.get("name").and_then(Value::as_str) == Some(name))
        .cloned()
        .collect::<Vec<_>>();
    if matches.len() > 1 {
        return Err(format!("more than one execution profile is named {name:?}"));
    }
    Ok(matches.into_iter().next())
}

fn bind_project(api: &ApiClient, options: &BindOptions) -> Result<(String, Value)> {
    let project_id = if let Some(project_id) = &options.project_id {
        project_id.clone()
    } else {
        let created = api.post(
            "/projects",
            &json!({
                "repository": options.project_repository,
                "idempotency_key": format!(
                    "{}:project:{}",
                    options.idempotency_key, options.compose_project
                ),
            }),
        )?;
        created
            .get("id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "Core returned no project id".to_string())?
            .to_string()
    };
    let mut config = api.get(&format!("/projects/{project_id}/config"))?;
    if !config_is_bound(&config) {
        config = api.put(
            &format!("/projects/{project_id}/config"),
            &config_payload(&config)?,
        )?;
        if !config_is_bound(&config) {
            return Err("Core did not persist the required project configuration".into());
        }
    }
    if config
        .get("configHash")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .is_empty()
    {
        return Err("project config has no configHash".into());
    }
    Ok((project_id, config))
}

fn bind_profile(api: &ApiClient, options: &BindOptions) -> Result<Value> {
    let name = options
        .profile_name
        .as_deref()
        .ok_or_else(|| "profile name is missing".to_string())?;
    if let Some(existing) = find_profile(api, name)? {
        let profile = api.get(&format!(
            "/execution-profiles/{}",
            existing
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "existing profile has no id".to_string())?
        ))?;
        let problems = profile_mismatches(&profile, &options.provider, &options.model);
        if !problems.is_empty() {
            return Err(format!(
                "the existing execution profile differs from the canonical contract: {}",
                problems.join(", ")
            ));
        }
        return Ok(profile);
    }
    let created = api.post(
        "/execution-profiles",
        &canonical_profile(
            name,
            &format!(
                "Pre-run binding for the real generation-2 recovery scenario; {DEFAULT_REASONING_NOTE}"
            ),
            &options.provider,
            &options.model,
        ),
    )?;
    let profile_id = created
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Core returned no execution profile".to_string())?;
    // The POST projection is not the executable projection. Read the profile
    // detail idempotently and validate the same object every consumer sees.
    let profile = api.get(&format!("/execution-profiles/{profile_id}"))?;
    let problems = profile_mismatches(&profile, &options.provider, &options.model);
    if !problems.is_empty() {
        return Err(format!(
            "Core persisted an execution profile that differs from the canonical contract: {}",
            problems.join(", ")
        ));
    }
    Ok(profile)
}

fn verify_grant(
    result: &Value,
    project_id: &str,
    config_hash: &str,
    profile: &Value,
) -> Result<()> {
    let grant = result
        .get("grant")
        .and_then(Value::as_object)
        .ok_or_else(|| "Core returned no execution-policy grant".to_string())?;
    let delegation = result
        .get("delegation")
        .and_then(Value::as_object)
        .ok_or_else(|| "Core returned no standing delegation".to_string())?;
    let mut problems = Vec::new();
    let expected_profile_revision = profile.get("revision").cloned().unwrap_or(Value::Null);
    let checks = [
        ("project_id", Value::String(project_id.to_string())),
        (
            "profile_id",
            profile.get("id").cloned().unwrap_or(Value::Null),
        ),
        (
            "profile_revision_id",
            profile.get("revisionId").cloned().unwrap_or(Value::Null),
        ),
        ("profile_revision", expected_profile_revision),
        (
            "profile_hash",
            profile.get("contentHash").cloned().unwrap_or(Value::Null),
        ),
        (
            "project_config_hash",
            Value::String(config_hash.to_string()),
        ),
    ];
    for (field, expected) in checks {
        if grant.get(field) != Some(&expected) {
            problems.push(field.to_string());
        }
    }
    if grant.get("acknowledged").and_then(Value::as_bool) != Some(true) {
        problems.push("acknowledged".into());
    }
    for field in ["autonomous", "subscription_confirmed"] {
        if grant.get(field).and_then(Value::as_bool) != Some(false) {
            problems.push(field.into());
        }
    }
    let delegation_id = grant
        .get("delegation_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if delegation_id.is_empty()
        || delegation.get("id").and_then(Value::as_str) != Some(delegation_id)
    {
        problems.push("delegation_id".into());
    }
    if delegation.get("projectId").and_then(Value::as_str) != Some(project_id) {
        problems.push("delegation.projectId".into());
    }
    if delegation
        .get("revision")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        <= 0
    {
        problems.push("delegation.revision".into());
    }
    if delegation
        .get("contentHash")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .is_empty()
    {
        problems.push("delegation.contentHash".into());
    }
    if delegation.get("autonomousStart").and_then(Value::as_bool) != Some(false) {
        problems.push("delegation.autonomousStart".into());
    }
    if !same_list(delegation.get("allowedPaths"), PROJECT_ALLOWED_PATHS) {
        problems.push("delegation.allowedPaths".into());
    }
    if !same_list(delegation.get("capabilities"), PROJECT_CAPABILITIES) {
        problems.push("delegation.capabilities".into());
    }
    if delegation
        .get("revokedAt")
        .is_some_and(|value| !value.is_null())
    {
        problems.push("delegation.revokedAt".into());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Core execution-policy grant differs from the binding: {}",
            problems.join(", ")
        ))
    }
}

fn bind_grant(
    api: &ApiClient,
    options: &BindOptions,
    project_id: &str,
    config: &Value,
    profile: &Value,
) -> Result<Value> {
    let revision = profile
        .get("revision")
        .and_then(Value::as_i64)
        .filter(|revision| *revision > 0)
        .ok_or_else(|| "execution profile has no usable revision identity".to_string())?;
    let content_hash = profile
        .get("contentHash")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "execution profile has no usable revision identity".to_string())?;
    let revision_id = profile
        .get("revisionId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "execution profile has no usable revision identity".to_string())?;
    let _ = revision_id;
    let result = api.post(
        &format!("/projects/{project_id}/execution-policy"),
        &json!({
            "execution_profile_id": profile.get("id").and_then(Value::as_str).unwrap_or_default(),
            "expected_revision": revision,
            "expected_revision_hash": content_hash,
            "project_config_hash": config.get("configHash").and_then(Value::as_str).unwrap_or_default(),
            "acknowledge": true,
            "autonomous": false,
            "subscription_confirmed": false,
            "idempotency_key": format!("{}:grant:{project_id}", options.idempotency_key),
        }),
    )?;
    verify_grant(
        &result,
        project_id,
        config
            .get("configHash")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        profile,
    )?;
    Ok(result)
}

fn interface(
    options: &BindOptions,
    project_id: &str,
    config: &Value,
    profile: &Value,
    grant: &Value,
) -> Value {
    let grant_record = grant.get("grant").cloned().unwrap_or_default();
    let delegation = grant.get("delegation").cloned().unwrap_or_default();
    json!({
        "project_id": project_id,
        "profile_id": profile.get("id").cloned().unwrap_or(Value::Null),
        "profile_revision": profile.get("revision").cloned().unwrap_or(Value::Null),
        "profile_revision_id": profile.get("revisionId").cloned().unwrap_or(Value::Null),
        "profile_content_hash": profile.get("contentHash").cloned().unwrap_or(Value::Null),
        "project_config_hash": config.get("configHash").cloned().unwrap_or(Value::Null),
        "base_commit": config.get("baseCommit").cloned().unwrap_or(Value::Null),
        "git_dir": options.git_dir,
        "core_api": options.core_api,
        "operator_token_file": options.operator_token_file.as_ref().map(|path| path.to_string_lossy().into_owned()),
        "core_database": options.core_database,
        "compose_project": options.compose_project,
        "provider": options.provider,
        "model": options.model,
        "grant_id": grant_record.get("delegation_id").cloned().unwrap_or(Value::Null),
        "delegation_id": delegation.get("id").cloned().unwrap_or(Value::Null),
        "created_utc": now_utc(),
    })
}

fn write_private_json(path: &Path, payload: &Value) -> Result<()> {
    ensure_dir(
        path.parent()
            .ok_or_else(|| "output path has no parent".to_string())?,
    )?;
    let temporary = path.with_file_name(format!(
        "{}.tmp.{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("interface"),
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    file.write_all(&serde_json::to_vec_pretty(payload).unwrap_or_default())
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    set_mode(&temporary, 0o600)?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("cannot replace {}: {error}", path.display())
    })?;
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot stat {}: {error}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() == 0 {
        let _ = fs::remove_file(path);
        return Err("interface output is not a regular non-empty file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.permissions().mode() & 0o777 != 0o600
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            let _ = fs::remove_file(path);
            return Err("interface output must be owned by the invoking user and mode 0600".into());
        }
    }
    Ok(())
}

fn read_token(path: Option<&Path>) -> Result<String> {
    let env_token = std::env::var("FACTORY_OPERATOR_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty());
    if env_token.is_some() && path.is_some() {
        return Err(
            "choose one operator token source: FACTORY_OPERATOR_TOKEN or --operator-token-file"
                .into(),
        );
    }
    if let Some(token) = env_token {
        return Ok(token);
    }
    let path = path.ok_or_else(|| {
        "an operator token is required via FACTORY_OPERATOR_TOKEN or --operator-token-file"
            .to_string()
    })?;
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("cannot stat token file: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("--operator-token-file must be a regular file, not a symlink".into());
    }
    if metadata.len() == 0 || metadata.len() > 4096 {
        return Err("--operator-token-file must contain 1..=4096 bytes".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("--operator-token-file must not be group/world readable".into());
        }
        if metadata.uid() != unsafe { libc::geteuid() } {
            return Err("--operator-token-file must be owned by the invoking user".into());
        }
    }
    let token = fs::read_to_string(path)
        .map_err(|error| format!("cannot read token file: {error}"))?
        .trim()
        .to_string();
    if token.len() < 16 {
        return Err("--operator-token-file is too short to be an operator token".into());
    }
    Ok(token)
}

pub fn plan_document(options: &BindOptions) -> Value {
    let name = options.profile_name.as_deref().unwrap_or("Real recovery");
    let profile = canonical_profile(
        name,
        &format!(
            "Pre-run binding for the real generation-2 recovery scenario; {DEFAULT_REASONING_NOTE}"
        ),
        &options.provider,
        &options.model,
    );
    json!({
        "status": "PLAN",
        "note": "existing Core APIs only; no model call, no subscription admission, no Core database access, no policy override",
        "steps": [
            {
                "step": "project",
                "request": {
                    "method": "POST",
                    "path": "/projects",
                    "body": {
                        "repository": options.project_repository.clone().unwrap_or_else(|| "<existing project>".into()),
                        "idempotency_key": format!("{}:project:{}", options.idempotency_key, options.compose_project),
                    },
                },
                "reuse": "GET /projects/{id}/config is unchanged, otherwise PUT with expectedRevision",
                "config": {
                    "allowedPaths": PROJECT_ALLOWED_PATHS,
                    "capabilities": PROJECT_CAPABILITIES,
                    "qualityProfile": PROJECT_QUALITY_PROFILE,
                    "active": true,
                },
            },
            {
                "step": "profile",
                "request": {"method": "POST", "path": "/execution-profiles", "body": profile},
                "reuse": "GET /execution-profiles and reuse only an exact canonical match",
            },
            {
                "step": "grant",
                "request": {
                    "method": "POST",
                    "path": "/projects/{project_id}/execution-policy",
                    "body": {
                        "execution_profile_id": "<profile id>",
                        "expected_revision": "<profile revision>",
                        "expected_revision_hash": "<profile contentHash>",
                        "project_config_hash": "<configHash>",
                        "acknowledge": true,
                        "autonomous": false,
                        "subscription_confirmed": false,
                        "idempotency_key": format!("{}:grant:<project id>", options.idempotency_key),
                    },
                },
            },
            {
                "step": "interface",
                "fields": [
                    "project_id",
                    "profile_id",
                    "profile_revision",
                    "profile_revision_id",
                    "profile_content_hash",
                    "project_config_hash",
                    "base_commit",
                    "git_dir",
                    "core_api",
                    "operator_token_file",
                    "core_database",
                    "compose_project",
                    "provider",
                    "model",
                    "grant_id",
                    "delegation_id",
                ],
            },
        ],
    })
}

pub fn run(options: &BindOptions) -> Result<()> {
    if options.plan {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan_document(options)).unwrap_or_default()
        );
        return Ok(());
    }
    let missing = [
        ("--core-api", options.core_api.is_some()),
        (
            "--operator-token-file",
            options.operator_token_file.is_some(),
        ),
        ("--output", options.output.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, present)| (!present).then_some(name))
    .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "missing required apply inputs: {}",
            missing.join(", ")
        ));
    }
    let token = read_token(options.operator_token_file.as_deref())?;
    let api = ApiClient::new_core(
        options
            .core_api
            .as_deref()
            .ok_or_else(|| "missing --core-api".to_string())?,
        token,
        Duration::from_secs(60),
    )?;
    let (project_id, config) = bind_project(&api, options)?;
    let profile = bind_profile(&api, options)?;
    let grant = bind_grant(&api, options, &project_id, &config, &profile)?;
    let interface = interface(options, &project_id, &config, &profile, &grant);
    let output = options
        .output
        .as_deref()
        .ok_or_else(|| "missing --output".to_string())?;
    write_private_json(output, &interface)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "status": "BOUND",
            "project_id": project_id,
            "profile_id": interface.get("profile_id").cloned().unwrap_or(Value::Null),
            "profile_content_hash": interface.get("profile_content_hash").cloned().unwrap_or(Value::Null),
            "project_config_hash": interface.get("project_config_hash").cloned().unwrap_or(Value::Null),
            "grant_id": interface.get("grant_id").cloned().unwrap_or(Value::Null),
            "delegation_id": interface.get("delegation_id").cloned().unwrap_or(Value::Null),
            "output": output.to_string_lossy(),
        }))
        .unwrap_or_default()
    );
    Ok(())
}

pub fn read_private_json(path: &Path) -> Result<Value> {
    read_json(path)
}

pub fn redact_error(error: &str) -> String {
    tail(error, 500)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn fixture(name: &str) -> Value {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../scripts/e2e/fixtures/parity")
            .join(name);
        read_json(&path).unwrap()
    }

    fn options() -> BindOptions {
        BindOptions {
            plan: true,
            core_api: None,
            operator_token_file: None,
            project_id: None,
            project_repository: Some("http://git-fixture:8080/repo.git".into()),
            compose_project: "e2e-recovery".into(),
            git_dir: None,
            core_database: None,
            output: None,
            profile_name: Some("Real recovery e2e-recovery".into()),
            provider: DEFAULT_PROVIDER.into(),
            model: DEFAULT_MODEL.into(),
            idempotency_key: DEFAULT_IDEMPOTENCY_KEY.into(),
            confirm_disposable_project: false,
        }
    }

    #[test]
    fn plan_matches_the_python_fixture() {
        let expected = fixture("bind-plan.json");
        let observed = plan_document(&options());
        assert_eq!(observed, expected);
    }

    #[test]
    fn canonical_profile_is_exact_and_mismatches_are_named() {
        let mut profile = canonical_profile("p", "d", DEFAULT_PROVIDER, DEFAULT_MODEL);
        let review_policy = profile
            .as_object_mut()
            .unwrap()
            .remove("review_policy")
            .unwrap();
        profile["reviewPolicy"] = review_policy;
        profile["executable"] = Value::Bool(true);
        let problems = profile_mismatches(&profile, DEFAULT_PROVIDER, DEFAULT_MODEL);
        assert!(problems.is_empty(), "{problems:?}");
        let mut policy = profile.clone();
        policy["reviewPolicy"] = json!({
            "minimumMode": "INDEPENDENT",
            "requiredSpecializations": ["security"],
        });
        assert!(
            profile_mismatches(&policy, DEFAULT_PROVIDER, DEFAULT_MODEL)
                .contains(&"reviewPolicy".to_string())
        );
        let mut legacy = profile.clone();
        legacy["roles"] = json!({"lead": {"provider": "opencode-go", "model": "x"}});
        assert!(
            profile_mismatches(&legacy, DEFAULT_PROVIDER, DEFAULT_MODEL)
                .contains(&"roles".to_string())
        );
        let mut inexact = profile.clone();
        inexact["executable"] = Value::Bool(false);
        assert!(
            profile_mismatches(&inexact, DEFAULT_PROVIDER, DEFAULT_MODEL)
                .contains(&"executable".to_string())
        );
        let mut auto = profile;
        auto["auto_start"] = json!({"enabled": true, "risk_classes": ["R0"]});
        assert!(
            profile_mismatches(&auto, DEFAULT_PROVIDER, DEFAULT_MODEL)
                .contains(&"autoStart".to_string())
        );
    }

    #[test]
    fn plan_refuses_the_installed_project_and_a_missing_source() {
        let mut installed = options();
        installed.compose_project = "software-factory".into();
        // from_flags is the CLI boundary that enforces the positive validation.
        let args = vec![
            "--plan".to_string(),
            "--compose-project".to_string(),
            "software-factory".to_string(),
            "--project-repository".to_string(),
            "http://git-fixture:8080/repo.git".to_string(),
        ];
        assert!(BindOptions::from_flags(&args).is_err());
        let args = vec![
            "--plan".to_string(),
            "--compose-project".to_string(),
            "e2e-recovery".to_string(),
        ];
        assert!(BindOptions::from_flags(&args).is_err());
        let _ = installed;
    }

    #[cfg(unix)]
    #[test]
    fn non_fixture_repository_requires_explicit_disposable_confirmation() {
        let base = vec![
            "--plan".to_string(),
            "--compose-project".to_string(),
            "e2e-recovery".to_string(),
            "--project-repository".to_string(),
            "https://example.invalid/recovery.git".to_string(),
        ];
        assert!(BindOptions::from_flags(&base).is_err());
        let mut confirmed = base;
        confirmed.push("--confirm-disposable-project".into());
        assert!(BindOptions::from_flags(&confirmed).is_ok());
        let product = vec![
            "--plan".to_string(),
            "--compose-project".to_string(),
            "e2e-recovery".to_string(),
            "--project-repository".to_string(),
            "https://github.com/software-factory/product.git".to_string(),
            "--confirm-disposable-project".to_string(),
        ];
        assert!(BindOptions::from_flags(&product).is_err());
    }

    #[test]
    fn token_file_must_be_private_and_long_enough() {
        use std::os::unix::fs::PermissionsExt;
        let root = env::temp_dir().join(format!("factory-bind-token-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let token = root.join("operator.token");
        fs::write(&token, "x".repeat(32)).unwrap();
        fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_token(Some(&token)).is_err());
        fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_token(Some(&token)).unwrap(), "x".repeat(32));
        fs::write(&token, "short").unwrap();
        assert!(read_token(Some(&token)).is_err());
        fs::write(&token, "x".repeat(32)).unwrap();
        let link = root.join("token.link");
        std::os::unix::fs::symlink(&token, &link).unwrap();
        assert!(read_token(Some(&link)).is_err());
        assert!(read_token(Some(&root)).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn interface_never_contains_the_token() {
        let options = options();
        let interface = interface(
            &options,
            "project-1",
            &json!({"configHash": "c", "baseCommit": "b"}),
            &json!({"id": "p", "revision": 1, "revisionId": "r", "contentHash": "h"}),
            &json!({"grant": {"delegation_id": "d"}, "delegation": {"id": "d"}}),
        );
        let encoded = serde_json::to_string(&interface).unwrap();
        assert!(!encoded.to_lowercase().contains("bearer"));
        assert!(!encoded.contains("test-token"));
        assert!(!encoded.contains("hunter2"));
    }
}

#[cfg(test)]
mod apply_tests {
    use super::*;
    use std::env;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    struct Captured {
        method: String,
        path: String,
        headers: String,
        body: String,
    }

    fn read_request(stream: &mut TcpStream) -> Option<Captured> {
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let read = stream.read(&mut buffer).ok()?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
            if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&bytes[..end]);
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let end = bytes.windows(4).position(|window| window == b"\r\n\r\n")?;
        let headers = String::from_utf8_lossy(&bytes[..end]).to_string();
        let body = String::from_utf8_lossy(&bytes[end + 4..]).to_string();
        let mut first = headers.lines().next()?.split_whitespace();
        Some(Captured {
            method: first.next()?.to_string(),
            path: first.next()?.to_string(),
            headers: headers.to_ascii_lowercase(),
            body,
        })
    }

    fn server(
        responses: Vec<(u16, String)>,
    ) -> (
        String,
        mpsc::Receiver<Vec<Captured>>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (sender, receiver) = mpsc::channel();
        let handle = thread::spawn(move || {
            let mut captures = Vec::new();
            let mut index = 0usize;
            let deadline = Instant::now() + Duration::from_secs(5);
            while index < responses.len() && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        if let Some(request) = read_request(&mut stream) {
                            let (status, body) = &responses[index];
                            let reason = if *status == 200 { "OK" } else { "Error" };
                            let _ = write!(
                                stream,
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            captures.push(request);
                            index += 1;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            let _ = sender.send(captures);
        });
        (format!("http://{address}"), receiver, handle)
    }

    #[cfg(unix)]
    #[test]
    fn apply_binds_project_profile_and_grant_without_leaking_the_token() {
        use std::os::unix::fs::PermissionsExt;

        let root = env::temp_dir().join(format!("factory-bind-apply-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let token_path = root.join("operator.token");
        fs::write(&token_path, "x".repeat(32)).unwrap();
        fs::set_permissions(&token_path, fs::Permissions::from_mode(0o600)).unwrap();
        let output = root.join("interface.json");

        let profile = canonical_profile(
            "Real recovery e2e-recovery",
            "d",
            DEFAULT_PROVIDER,
            DEFAULT_MODEL,
        );
        let mut post_projection = profile.clone();
        post_projection["id"] = json!("profile-1");
        let mut get_projection = profile.clone();
        let review_policy = get_projection
            .as_object_mut()
            .unwrap()
            .remove("review_policy")
            .unwrap();
        get_projection["reviewPolicy"] = review_policy;
        get_projection["id"] = json!("profile-1");
        get_projection["revision"] = json!(1);
        get_projection["revisionId"] = json!("revision-1");
        get_projection["contentHash"] = json!("c".repeat(64));
        get_projection["executable"] = json!(true);
        let grant = json!({
            "grant": {
                "delegation_id": "delegation-1",
                "project_id": "project-1",
                "profile_id": "profile-1",
                "profile_revision_id": "revision-1",
                "profile_revision": 1,
                "profile_hash": "c".repeat(64),
                "project_config_hash": "h".repeat(64),
                "acknowledged": true,
                "autonomous": false,
                "subscription_confirmed": false,
            },
            "delegation": {
                "id": "delegation-1",
                "projectId": "project-1",
                "revision": 1,
                "contentHash": "d".repeat(64),
                "autonomousStart": false,
                "allowedPaths": ["src"],
                "capabilities": ["repository-edit", "generic-toolchain"],
                "revokedAt": null,
            },
        });
        let responses = vec![
            (200, json!({"id": "project-1"}).to_string()),
            (200, json!({"active": false, "revision": 1}).to_string()),
            (
                200,
                json!({
                    "active": true,
                    "allowedPaths": ["src"],
                    "capabilities": ["repository-edit", "generic-toolchain"],
                    "qualityProfile": "generic",
                    "configHash": "h".repeat(64),
                    "baseCommit": "b".repeat(40),
                })
                .to_string(),
            ),
            (200, json!({"profiles": []}).to_string()),
            (200, post_projection.to_string()),
            (200, get_projection.to_string()),
            (200, grant.to_string()),
        ];
        let (url, captured, server) = server(responses);
        let options = BindOptions {
            plan: false,
            core_api: Some(url),
            operator_token_file: Some(token_path),
            project_id: None,
            project_repository: Some("http://git-fixture:8080/repo.git".into()),
            compose_project: "e2e-recovery".into(),
            git_dir: Some("/run/git/server".into()),
            core_database: None,
            output: Some(output.clone()),
            profile_name: Some("Real recovery e2e-recovery".into()),
            provider: DEFAULT_PROVIDER.into(),
            model: DEFAULT_MODEL.into(),
            idempotency_key: DEFAULT_IDEMPOTENCY_KEY.into(),
            confirm_disposable_project: false,
        };
        run(&options).unwrap();
        let requests = captured
            .recv_timeout(Duration::from_secs(6))
            .expect("captured requests");
        server.join().unwrap();
        assert_eq!(requests.len(), 7);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].path, "/projects");
        assert!(requests[0].body.contains("git-fixture:8080/repo.git"));
        assert!(requests[1].path.ends_with("/config"));
        assert_eq!(requests[2].method, "PUT");
        assert!(requests[2].body.contains("\"expectedRevision\":1"));
        assert_eq!(requests[3].path, "/execution-profiles");
        assert_eq!(requests[4].method, "POST");
        assert!(requests[4].body.contains("\"category\":\"BALANCED\""));
        assert!(!requests[4].body.contains("\"executable\""));
        assert_eq!(requests[5].method, "GET");
        assert_eq!(requests[5].path, "/execution-profiles/profile-1");
        assert!(requests[6].path.ends_with("/execution-policy"));
        assert!(requests[6].body.contains("\"autonomous\":false"));
        assert!(
            requests[6]
                .body
                .contains("\"subscription_confirmed\":false")
        );
        for request in &requests {
            assert!(
                request
                    .headers
                    .contains("authorization: bearer xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx")
            );
            assert!(request.headers.contains("origin: http://127.0.0.1:"));
        }
        let interface = read_json(&output).unwrap();
        assert_eq!(interface["project_id"], "project-1");
        assert_eq!(interface["profile_id"], "profile-1");
        assert_eq!(interface["grant_id"], "delegation-1");
        let mode = fs::metadata(&output).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let encoded = fs::read_to_string(&output).unwrap();
        assert!(!encoded.contains(&"x".repeat(32)));
        let _ = fs::remove_dir_all(root);
    }
}
