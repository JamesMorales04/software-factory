//! Command orchestration for the Rust environment builder.
//!
//! `descriptor`, `self-test`, `resolve`, `build`, `fetch` and `check` are
//! implemented and the Rust binary is the image entrypoint. The CLI never
//! reports success for an operation it did not perform. Real Nix/devenv
//! execution in the current image remains `NOT_TESTED`; the deterministic
//! policy, receipt, metadata, SBOM and process-capture paths are unit-tested.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

use crate::planning::environment::{
    EnvironmentBlocker, EnvironmentBlockerCode, EnvironmentBuilderStatus, EnvironmentError,
};

use super::closure;
use super::disk::{self, DiskBudget};
use super::metadata;
use super::nix::{self, BuildLog};
use super::policy::{self, BuilderCheck};
use super::receipt::{self, ReceiptBinding, ReceiptInput};
use super::request::{self, BuilderRequest};
use super::sbom;
use super::util::{builder_error, ensure_ascii, now_rfc3339, write_json};

/// Build and check must realize the frozen environment from the same absolute
/// workspace path. devenv embeds that path in the shell-env derivation, so a
/// separate `check-workspace` path changes the Nix output path even when every
/// package and input matches the frozen build receipt.
fn frozen_environment_workspace(run_dir: &Path) -> PathBuf {
    run_dir.join("workspace")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOutcome {
    Passed,
    Failed,
}

struct CheckArgs {
    request: String,
    workspace: Option<String>,
    output: Option<String>,
    check_id: Option<String>,
}

fn parse_check_args(args: &[String]) -> Result<CheckArgs, EnvironmentError> {
    let mut request = None;
    let mut workspace = None;
    let mut output = None;
    let mut check_id = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .cloned()
            .ok_or_else(|| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("{flag} requires a value"),
                )
            })?;
        match flag {
            "--request" => request = Some(value),
            "--workspace" => workspace = Some(value),
            "--output" => output = Some(value),
            "--check-id" => check_id = Some(value),
            other => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("unknown argument: {other}"),
                ));
            }
        }
        index += 2;
    }
    let request = request.filter(|value| !value.is_empty()).ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "a request JSON file is required",
        )
    })?;
    Ok(CheckArgs {
        request,
        workspace: workspace.filter(|value| !value.is_empty()),
        output: output.filter(|value| !value.is_empty()),
        check_id: check_id.filter(|value| !value.is_empty()),
    })
}

fn get_str(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn with_license_decisions(mut plan: Value, request: &BuilderRequest) -> Value {
    let decisions = request.license_decisions();
    if !decisions.is_empty() {
        plan["licenseDecisions"] = Value::Array(decisions);
    }
    plan
}

fn validate_receipt(spec: &Value, receipt: Option<&Value>) -> Result<Value, EnvironmentError> {
    let Some(receipt) = receipt else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "the check request has no build receipt",
        ));
    };
    if receipt.get("status").and_then(Value::as_str) != Some("SUCCEEDED") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "the check request receipt did not succeed",
        ));
    }
    if receipt.get("specSha256") != spec.get("specSha256") {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the receipt binds a different environment spec",
        ));
    }
    if receipt.get("platform") != spec.get("platform")
        || receipt.get("builderImage") != spec.get("builderImage")
        || receipt.get("builderImageDigest") != spec.get("builderImageDigest")
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the receipt builder identity does not match the spec",
        ));
    }
    let null = Value::Null;
    let attestation = receipt.get("sandboxAttestation").unwrap_or(&null);
    for field in [
        "nonRoot",
        "noSecrets",
        "noHostNetwork",
        "noHostSocket",
        "noHostMount",
        "sandbox",
        "boundedResources",
    ] {
        if attestation.get(field).and_then(Value::as_bool) != Some(true) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                "the receipt lacks a complete sandbox attestation",
            ));
        }
    }
    if attestation.get("impure").and_then(Value::as_bool) != Some(false) {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSandboxDenied,
            "the receipt records impure evaluation",
        ));
    }
    if receipt
        .get("outputSha256")
        .and_then(Value::as_str)
        .is_none_or(|value| value.is_empty())
    {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentHashMismatch,
            "the receipt has no output digest",
        ));
    }
    Ok(receipt.clone())
}

struct ValidatedRequest {
    spec: Value,
    plan: Value,
    files: Vec<policy::EnvironmentFile>,
    resources: crate::planning::environment::ResourceLimits,
    frozen_sbom_sha256: String,
    environment_digest: String,
}

fn validate_request(
    request: &BuilderRequest,
    source_workspace: &Path,
) -> Result<ValidatedRequest, EnvironmentError> {
    let Some(spec_value) = request.spec.as_ref() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the check request has no spec",
        ));
    };
    let Some(plan_value) = request.plan.as_ref() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "the check request has no plan",
        ));
    };
    let actual_nix = request::nix_version()?;
    let actual_devenv = request::devenv_version()?;
    let descriptor = request::descriptor();
    let (spec, plan) = policy::validate_spec_and_plan(
        spec_value,
        plan_value,
        &actual_nix,
        &actual_devenv,
        &descriptor.image,
        &descriptor.digest,
        &descriptor.platform,
    )?;
    let plan = with_license_decisions(plan, request);
    let files = policy::validate_environment_files(&plan, source_workspace)?;
    policy::validate_workspace_environment_overrides(source_workspace)?;
    policy::validate_workspace_paths(source_workspace)?;
    policy::validate_nix_constructs(&files)?;
    policy::validate_nix_config_ast(&files)?;
    policy::validate_lock_pins(&files, &plan, &spec)?;
    policy::validate_secrets(&files, &std::env::vars().collect::<Vec<_>>())?;
    policy::validate_license_inventory(&spec, &plan)?;
    let frozen_sbom_sha256 = policy::validate_sbom_binding(&spec, &plan)?;
    let null = Value::Null;
    let nix = plan.get("nix").unwrap_or(&null);
    policy::validate_sandbox(nix.get("sandbox").unwrap_or(&null))?;
    let resources = policy::validate_resources(plan.get("resources").unwrap_or(&null))?;
    let user = std::env::var("FACTORY_ENVIRONMENT_BUILDER_REQUEST_ID").unwrap_or_default();
    let environment_digest = policy::validate_environment_digest(&spec, &plan, &user)?;
    Ok(ValidatedRequest {
        spec,
        plan,
        files,
        resources,
        frozen_sbom_sha256,
        environment_digest,
    })
}

fn write_check_failure(
    run_dir: &Path,
    error: &EnvironmentError,
    started: Instant,
    disk_budget: Option<&DiskBudget>,
) -> Result<(), EnvironmentError> {
    let result = json!({
        "schemaVersion": super::util::SCHEMA_VERSION,
        "status": "FAILED",
        "error": {
            "code": error.code.as_str(),
            "message": &error.message,
        },
        "durationMs": started.elapsed().as_millis() as u64,
        "createdAt": now_rfc3339(),
    });
    write_json(&run_dir.join("check-result.json"), &result, 0o600).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot write the check result: {error}"),
        )
    })?;
    if error.code == EnvironmentBlockerCode::EnvironmentResourceLimit
        && let Some(disk_budget) = disk_budget
    {
        let (used, complete) = disk_budget.usage();
        let mut record = disk_budget.failure_record("check", used, complete);
        record["error"] = json!({
            "code": error.code.as_str(),
            "message": &error.message,
        });
        record["createdAt"] = json!(now_rfc3339());
        write_json(&run_dir.join("disk-failure.json"), &record, 0o600).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot write the disk failure: {error}"),
            )
        })?;
    }
    Ok(())
}

/// Run one frozen `SpecCheck` inside the exact restored environment.
pub fn check(args: &[String]) -> Result<CheckOutcome, EnvironmentError> {
    let started = Instant::now();
    let parsed = parse_check_args(args)?;
    let request = request::load_request(&parsed.request)?;
    let source_workspace =
        request::workspace(&request, parsed.workspace.as_deref().map(Path::new))?;
    let run_dir = request::run_dir(&request, parsed.output.as_deref().map(Path::new))?;
    let check_id = parsed.check_id;
    let mut disk_budget: Option<DiskBudget> = None;
    let result = (|| {
        let validated = validate_request(&request, &source_workspace)?;
        policy::validate_fetch_policy(&request, &validated.plan, "check")?;
        let receipt = validate_receipt(&validated.spec, request.receipt.as_ref())?;
        let check_value = request.check.as_ref().ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "the check request has no check document",
            )
        })?;
        let builder_check: BuilderCheck = policy::validate_check(check_value)?;
        if let Some(check_id) = &check_id
            && check_id != &builder_check.check_id
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "the requested check id does not match the check document",
            ));
        }
        if std::env::var("FACTORY_ENVIRONMENT_BUILDER_SHARED_STORE")
            .ok()
            .as_deref()
            != Some("1")
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentBuilderUnavailable,
                "the builder requires a persistent verified Nix store cache; unsigned local closure import is not supported",
            ));
        }
        let check_workspace = run_dir.join("check-workspace");
        let budget = disk::builder_disk_budget(&validated.resources, &run_dir, &check_workspace);
        disk_budget = Some(budget.clone());
        nix::prepare_workspace(&source_workspace, &check_workspace, false)?;
        nix::write_environment_files(&check_workspace, &validated.files)?;
        // Realize the frozen environment from the same canonical environment
        // workspace path the build used. devenv embeds the workspace path
        // (and its source inputs) in the shell derivation, so evaluating the
        // candidate checkout at `/cache/check-workspace` created a different
        // shell-env store path even though every package matched the receipt.
        // The check command still runs against the candidate checkout via
        // `env -C` under the verified frozen environment.
        let environment_workspace = frozen_environment_workspace(&run_dir);
        if environment_workspace.exists() {
            std::fs::remove_dir_all(&environment_workspace).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot reset the frozen environment workspace: {error}"),
                )
            })?;
        }
        std::fs::create_dir_all(&environment_workspace).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot create the frozen environment workspace: {error}"),
            )
        })?;
        nix::write_environment_files(&environment_workspace, &validated.files)?;
        budget.check()?;
        let mut log = BuildLog::new(&run_dir.join("check.log"))?;
        let root = nix::realize_environment(
            &environment_workspace,
            &run_dir,
            true,
            &validated.resources,
            std::time::Duration::from_secs(u64::from(validated.resources.timeout_secs)),
            &mut log,
            None,
            Some(&budget),
        )?;
        budget.check()?;
        let manifest = nix::closure_manifest(std::slice::from_ref(&root))?;
        let output_sha256 = nix::environment_digest(
            &get_str(&validated.spec, "specSha256"),
            &get_str(&validated.spec, "platform"),
            &root,
            &manifest,
            &validated.frozen_sbom_sha256,
        )?;
        if receipt.get("outputSha256").and_then(Value::as_str) != Some(output_sha256.as_str()) {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "the restored environment does not match the frozen build receipt",
            ));
        }
        let cwd = if builder_check.cwd == "." {
            check_workspace.clone()
        } else {
            check_workspace.join(&builder_check.cwd)
        };
        if !cwd.is_dir() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("check working directory {} is missing", builder_check.cwd),
            ));
        }
        policy::validate_tool_store_paths(&request.tool_store_paths)?;
        let output = nix::run_check_with_path(
            &environment_workspace,
            &run_dir,
            &cwd,
            &builder_check.argv,
            std::time::Duration::from_secs(u64::from(builder_check.timeout_secs)),
            &validated.resources,
            &mut log,
            builder_check.expect_exit,
            Some(&budget),
            &request.tool_store_paths,
        )?;
        budget.check()?;
        let passed = output.returncode == builder_check.expect_exit;
        let check_id_value = builder_check.check_id.clone();
        let result = json!({
            "schemaVersion": super::util::SCHEMA_VERSION,
            "status": if passed { "PASSED" } else { "FAILED" },
            "checkId": check_id_value,
            "description": builder_check.description,
            "specSha256": get_str(&validated.spec, "specSha256"),
            "environmentRevisionSha256": &request.environment_revision_sha256,
            "environmentRevisionSeq": request.environment_revision_seq,
            "outputSha256": receipt.get("outputSha256").cloned().unwrap_or(Value::Null),
            "exitCode": output.returncode,
            "expectExit": builder_check.expect_exit,
            "stdout": output.stdout,
            "stderr": output.stderr,
            "stderrTail": nix::last_nonempty_line(&output.stderr),
            "stdoutTruncated": output.stdout_truncated,
            "stderrTruncated": output.stderr_truncated,
            "durationMs": started.elapsed().as_millis() as u64,
            "createdAt": now_rfc3339(),
        });
        write_json(&run_dir.join("check-result.json"), &result, 0o600).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot write the check result: {error}"),
            )
        })?;
        // Python prints the status object in insertion order (status, checkId),
        // not with sort_keys; preserve those bytes for broker parity.
        let status = if passed { "PASSED" } else { "FAILED" };
        let id_json = ensure_ascii(&serde_json::to_string(&check_id_value).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot serialize the check output: {error}"),
            )
        })?);
        println!("{{\"status\": \"{status}\", \"checkId\": {id_json}}}");
        Ok(if passed {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        })
    })();
    match result {
        Ok(outcome) => Ok(outcome),
        Err(error) => {
            let _ = write_check_failure(&run_dir, &error, started, disk_budget.as_ref());
            Err(error)
        }
    }
}

struct OperationArgs {
    request: String,
    workspace: Option<String>,
    output: Option<String>,
}

fn parse_operation_args(args: &[String]) -> Result<OperationArgs, EnvironmentError> {
    let mut request = None;
    let mut workspace = None;
    let mut output = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .cloned()
            .ok_or_else(|| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("{flag} requires a value"),
                )
            })?;
        match flag {
            "--request" => request = Some(value),
            "--workspace" => workspace = Some(value),
            "--output" => output = Some(value),
            other => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("unknown argument: {other}"),
                ));
            }
        }
        index += 2;
    }
    let request = request.filter(|value| !value.is_empty()).ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "a request JSON file is required",
        )
    })?;
    Ok(OperationArgs {
        request,
        workspace: workspace.filter(|value| !value.is_empty()),
        output: output.filter(|value| !value.is_empty()),
    })
}

fn resolution_file(workspace: &Path, name: &str, origin: &str) -> Result<Value, EnvironmentError> {
    let path = workspace.join(name);
    if !path.is_file() {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("the generated environment has no {name}"),
        ));
    }
    let content = fs::read_to_string(&path).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("cannot read {name}: {error}"),
        )
    })?;
    if content.len() > policy::MAX_ENVIRONMENT_FILE_BYTES {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("{name} exceeds its byte bound"),
        ));
    }
    let document: Value = serde_json::from_str(&content).map_err(|_| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("{name} is not a valid lock document"),
        )
    })?;
    let valid = document.is_object()
        && !document.as_object().is_some_and(|object| object.is_empty())
        && (name != "flake.lock" || document.get("nodes").is_some_and(|nodes| nodes.is_object()));
    if !valid {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentPinMissing,
            format!("{name} is not a valid lock document"),
        ));
    }
    Ok(json!({
        "path": name,
        "sha256": super::util::sha256_text(&content),
        "origin": origin,
        "content": content,
    }))
}

fn request_network(request: &BuilderRequest) -> Result<String, EnvironmentError> {
    match &request.fetch_network {
        None => Ok("none".to_owned()),
        Some(Value::String(value)) => Ok(value.clone()),
        Some(value) => Err(builder_error(
            EnvironmentBlockerCode::EnvironmentNetworkDenied,
            format!("fetch network {value} is not approved"),
        )),
    }
}

/// Resolve and pin a generated environment before Core freezes the spec.
pub fn resolve(args: &[String]) -> Result<(), EnvironmentError> {
    let parsed = parse_operation_args(args)?;
    let request = request::load_request(&parsed.request)?;
    let source_workspace =
        request::workspace(&request, parsed.workspace.as_deref().map(Path::new))?;
    let run_dir = request::run_dir(&request, parsed.output.as_deref().map(Path::new))?;
    let descriptor = request::descriptor();
    let actual_nix = request::nix_version()?;
    let actual_devenv = request::devenv_version()?;
    let plan_value = request.plan.as_ref().ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            "the resolve request has no plan",
        )
    })?;
    let (plan, files, resources) = policy::validate_resolution_plan(
        plan_value,
        &source_workspace,
        &descriptor.image,
        &descriptor.digest,
        &descriptor.platform,
    )?;
    policy::validate_nix_config_ast(&files)?;
    policy::validate_fetch_policy(&request, &plan, "resolve")?;
    let network = request_network(&request)?;
    let proxy = request.fetch_proxy.clone();
    let offline = network == "none";
    let build_workspace = run_dir.join("workspace");
    let budget = disk::builder_disk_budget(&resources, &run_dir, &build_workspace);
    let result = (|| {
        nix::prepare_workspace(&source_workspace, &build_workspace, true)?;
        nix::write_environment_files(&build_workspace, &files)?;
        budget.check()?;
        let environment = nix::child_environment(
            &build_workspace,
            &run_dir,
            offline,
            &resources,
            proxy.as_deref().filter(|_| !offline),
        );
        let existing = [
            ("flake.lock", build_workspace.join("flake.lock").is_file()),
            ("devenv.lock", build_workspace.join("devenv.lock").is_file()),
        ];
        let timeout = std::time::Duration::from_secs(u64::from(resources.timeout_secs));
        let mut log = BuildLog::new(&run_dir.join("resolve.log"))?;
        if !existing[0].1 && build_workspace.join("flake.nix").is_file() {
            let mut command = vec!["nix".to_owned(), "flake".to_owned(), "lock".to_owned()];
            if offline {
                command.push("--offline".to_owned());
            }
            nix::run_logged(
                &command,
                &build_workspace,
                &environment,
                timeout,
                &mut log,
                EnvironmentBlockerCode::EnvironmentPinMissing,
                offline,
                &[],
                Some(&budget),
            )?;
        }
        if !existing[1].1
            && (build_workspace.join("devenv.nix").is_file()
                || build_workspace.join("devenv.yaml").is_file())
        {
            nix::run_logged(
                &["devenv".to_owned(), "update".to_owned()],
                &build_workspace,
                &environment,
                timeout,
                &mut log,
                EnvironmentBlockerCode::EnvironmentPinMissing,
                offline,
                &[],
                Some(&budget),
            )?;
        }
        let mut resolution_files = Vec::new();
        for (name, was_project) in existing {
            if build_workspace.join(name).is_file() {
                resolution_files.push(resolution_file(
                    &build_workspace,
                    name,
                    if was_project { "PROJECT" } else { "GENERATED" },
                )?);
            }
        }
        if resolution_files.is_empty() {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                "the environment builder resolved no flake.lock or devenv.lock",
            ));
        }
        let root = nix::realize_environment(
            &build_workspace,
            &run_dir,
            offline,
            &resources,
            timeout,
            &mut log,
            proxy.as_deref().filter(|_| !offline),
            Some(&budget),
        )?;
        let pin = get_nixpkgs(&plan)?;
        let packages = metadata::package_metadata(&pin, &plan, &environment, timeout, &mut log)?;
        let (manifest, exclude) = if plan.get("source").and_then(Value::as_str) == Some("GENERATED")
        {
            let roots: Vec<String> = packages
                .iter()
                .map(|package| package.store_path.clone())
                .collect();
            (nix::closure_manifest(&roots)?, BTreeSet::new())
        } else {
            let profile = closure::environment_profile(&build_workspace, &run_dir);
            let closure_root = profile.unwrap_or_else(|| root.clone());
            let manifest = nix::closure_manifest(std::slice::from_ref(&closure_root))?;
            let mut exclude = BTreeSet::new();
            exclude.insert(closure_root);
            (manifest, exclude)
        };
        let closure_licenses = closure::closure_license_entries(
            &plan,
            &manifest,
            &environment,
            timeout,
            &mut log,
            &exclude,
        )?;
        budget.check()?;
        let resolution = json!({
            "schemaVersion": super::util::SCHEMA_VERSION,
            "planSha256": get_str(&plan, "planSha256"),
            "files": resolution_files,
            "nixVersion": actual_nix,
            "devenvVersion": actual_devenv,
            "packages": serde_json::to_value(&packages).map_err(|error| builder_error(EnvironmentBlockerCode::EnvironmentPlanInvalid, format!("cannot serialize package metadata: {error}")))?,
            "closureLicenses": serde_json::to_value(&closure_licenses).map_err(|error| builder_error(EnvironmentBlockerCode::EnvironmentLicenseUnknown, format!("cannot serialize closure licenses: {error}")))?,
        });
        write_json(&run_dir.join("resolution.json"), &resolution, 0o600).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot write the resolution: {error}"),
            )
        })?;
        println!(
            "{}",
            super::util::json_spaced_ascii(&resolution).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot serialize the resolution output: {error}"),
                )
            })?
        );
        Ok(())
    })();
    if let Err(error) = &result
        && error.code == EnvironmentBlockerCode::EnvironmentResourceLimit
    {
        let (used, complete) = budget.usage();
        let mut record = budget.failure_record("resolve", used, complete);
        record["error"] = json!({"code": error.code.as_str(), "message": &error.message});
        record["createdAt"] = json!(now_rfc3339());
        let _ = write_json(&run_dir.join("disk-failure.json"), &record, 0o600);
    }
    result
}

struct BuildArgs {
    request: String,
    workspace: Option<String>,
    output: Option<String>,
    phase: String,
}

fn parse_build_args(
    args: &[String],
    forced_phase: Option<&str>,
) -> Result<BuildArgs, EnvironmentError> {
    let mut request = None;
    let mut workspace = None;
    let mut output = None;
    let mut phase = forced_phase.unwrap_or("build").to_owned();
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .cloned()
            .ok_or_else(|| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("{flag} requires a value"),
                )
            })?;
        match flag {
            "--request" => request = Some(value),
            "--workspace" => workspace = Some(value),
            "--output" => output = Some(value),
            "--phase" if forced_phase.is_none() => phase = value,
            other => {
                return Err(builder_error(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("unknown argument: {other}"),
                ));
            }
        }
        index += 2;
    }
    if phase != "fetch" && phase != "build" {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "phase must be fetch or build",
        ));
    }
    let request = request.filter(|value| !value.is_empty()).ok_or_else(|| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentSpecInvalid,
            "a request JSON file is required",
        )
    })?;
    Ok(BuildArgs {
        request,
        workspace: workspace.filter(|value| !value.is_empty()),
        output: output.filter(|value| !value.is_empty()),
        phase,
    })
}

pub fn validate_build_cli(args: &[String], forced_phase: Option<&str>) -> Result<(), String> {
    parse_build_args(args, forced_phase)
        .map(|_| ())
        .map_err(|error| error.message)
}

fn write_build_json(path: &Path, value: &Value) -> Result<(), EnvironmentError> {
    write_json(path, value, 0o600).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot write {}: {error}", path.display()),
        )
    })
}

fn write_build_failure(
    run_dir: &Path,
    spec: Option<&Value>,
    error: &EnvironmentError,
    started: Instant,
    resources: Option<&crate::planning::environment::ResourceLimits>,
    budget: Option<&DiskBudget>,
) {
    let binding = spec.map(ReceiptBinding::from_json).unwrap_or_default();
    let blockers = vec![EnvironmentBlocker {
        code: error.code,
        message: error.message.clone(),
    }];
    let attestation = receipt::observe_attestation(
        resources.unwrap_or(&crate::planning::environment::ResourceLimits::default()),
        false,
        false,
    );
    let failed = receipt::build_receipt(
        &binding,
        ReceiptInput {
            status: EnvironmentBuilderStatus::Failed,
            store_path: "",
            output_sha256: "",
            log_ref: "build.log",
            attestation,
            blockers,
            duration_ms: started.elapsed().as_millis() as u64,
            sbom_sha256: "",
        },
    );
    let _ = write_json(&run_dir.join("result.json"), &failed, 0o600);
    let evidence = json!({
        "schemaVersion": super::util::SCHEMA_VERSION,
        "status": "FAILED",
        "error": {"code": error.code.as_str(), "message": &error.message},
        "createdAt": now_rfc3339(),
    });
    let _ = write_json(&run_dir.join("builder-evidence.json"), &evidence, 0o600);
    if error.code == EnvironmentBlockerCode::EnvironmentResourceLimit
        && let Some(budget) = budget
    {
        let (used, complete) = budget.usage();
        let mut record = budget.failure_record("build", used, complete);
        record["error"] = json!({"code": error.code.as_str(), "message": &error.message});
        record["createdAt"] = json!(now_rfc3339());
        let _ = write_json(&run_dir.join("disk-failure.json"), &record, 0o600);
    }
}

/// Build/fetch the exact frozen environment and emit the receipt/SBOM evidence.
pub fn build(args: &[String], forced_phase: Option<&str>) -> Result<(), EnvironmentError> {
    let started = Instant::now();
    let parsed = parse_build_args(args, forced_phase)?;
    let request = request::load_request(&parsed.request)?;
    let source_workspace =
        request::workspace(&request, parsed.workspace.as_deref().map(Path::new))?;
    let run_dir = request::run_dir(&request, parsed.output.as_deref().map(Path::new))?;
    let phase = parsed.phase.as_str();
    let mut budget: Option<DiskBudget> = None;
    let mut spec_for_failure: Option<Value> = None;
    let result = (|| {
        let validated = validate_request(&request, &source_workspace)?;
        spec_for_failure = Some(validated.spec.clone());
        policy::validate_fetch_policy(&request, &validated.plan, phase)?;
        let plan = &validated.plan;
        let spec = &validated.spec;
        let build_workspace = run_dir.join("workspace");
        let disk = disk::builder_disk_budget(&validated.resources, &run_dir, &build_workspace);
        budget = Some(disk.clone());
        nix::prepare_workspace(&source_workspace, &build_workspace, phase == "build")?;
        nix::write_environment_files(&build_workspace, &validated.files)?;
        disk.check()?;
        let network = request_network(&request)?;
        let offline = phase == "build" || network == "none";
        let proxy = request.fetch_proxy.as_deref().filter(|_| !offline);
        let environment = nix::child_environment(
            &build_workspace,
            &run_dir,
            offline,
            &validated.resources,
            proxy,
        );
        let timeout = std::time::Duration::from_secs(u64::from(validated.resources.timeout_secs));
        let mut log = BuildLog::new(&run_dir.join("build.log"))?;
        let root = nix::realize_environment(
            &build_workspace,
            &run_dir,
            offline,
            &validated.resources,
            timeout,
            &mut log,
            proxy,
            Some(&disk),
        )?;
        disk.check()?;
        metadata::verify_command_executables(
            &build_workspace,
            &run_dir,
            plan,
            offline,
            &validated.resources,
            timeout,
            proxy,
        )?;
        let manifest = nix::closure_manifest(std::slice::from_ref(&root))?;
        let pin = get_nixpkgs(plan)?;
        let packages = metadata::package_metadata(&pin, plan, &environment, timeout, &mut log)?;
        let package_values = serde_json::to_value(&packages).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("cannot serialize package metadata: {error}"),
            )
        })?;
        let (_license_root, license_manifest, exclude) =
            if plan.get("source").and_then(Value::as_str) == Some("GENERATED") {
                let roots: Vec<String> = packages
                    .iter()
                    .map(|package| package.store_path.clone())
                    .collect();
                let license_manifest = if roots.is_empty() {
                    Vec::new()
                } else {
                    nix::closure_manifest(&roots)?
                };
                (root.clone(), license_manifest, BTreeSet::new())
            } else {
                let profile = closure::environment_profile(&build_workspace, &run_dir);
                let license_root = profile.unwrap_or_else(|| root.clone());
                let license_manifest = nix::closure_manifest(std::slice::from_ref(&license_root))?;
                let mut exclude = BTreeSet::new();
                exclude.insert(license_root.clone());
                (license_root, license_manifest, exclude)
            };
        let closure_licenses = closure::closure_license_entries(
            plan,
            &license_manifest,
            &environment,
            timeout,
            &mut log,
            &exclude,
        )?;
        let output_sha = nix::environment_digest(
            &get_str(spec, "specSha256"),
            &get_str(spec, "platform"),
            &root,
            &manifest,
            &validated.frozen_sbom_sha256,
        )?;
        if phase == "fetch" {
            let fetch_result = json!({
                "schemaVersion": super::util::SCHEMA_VERSION,
                "status": "FETCHED",
                "specSha256": get_str(spec, "specSha256"),
                "storePath": root,
                "outputSha256": output_sha,
                "environmentDigest": validated.environment_digest,
                "closureManifestSha256": nix::closure_manifest_sha256(&manifest)?,
                "closureEntries": manifest.len(),
                "durationMs": started.elapsed().as_millis() as u64,
            });
            write_json(&run_dir.join("fetch-result.json"), &fetch_result, 0o600).map_err(
                |error| {
                    builder_error(
                        EnvironmentBlockerCode::EnvironmentBuildFailed,
                        format!("cannot write the fetch result: {error}"),
                    )
                },
            )?;
            println!(
                "{}",
                super::util::json_spaced_ascii(&fetch_result).map_err(|error| {
                    builder_error(
                        EnvironmentBlockerCode::EnvironmentBuildFailed,
                        format!("cannot serialize the fetch result: {error}"),
                    )
                })?
            );
            return Ok(());
        }
        let package_array = package_values.as_array().cloned().unwrap_or_default();
        let document = sbom::build_sbom(
            spec,
            plan,
            &manifest,
            &closure_licenses,
            &package_array,
            &get_str(spec, "nixVersion"),
            &get_str(spec, "devenvVersion"),
        )?;
        let sbom_document_sha = sbom::sbom_sha256(&document)?;
        write_build_json(&run_dir.join("sbom.cdx.json"), &document)?;
        write_build_json(
            &run_dir.join("sbom-digest.json"),
            &json!({
                "schemaVersion": super::util::SCHEMA_VERSION,
                "frozenSbomSha256": &validated.frozen_sbom_sha256,
                "licenseInventoryEntriesSha256": &validated.frozen_sbom_sha256,
                "cycloneDxDocumentSha256": &sbom_document_sha,
                "matchesFrozenSpec": validated.frozen_sbom_sha256 == get_str(spec, "sbomSha256"),
            }),
        )?;
        let inventory = sbom::license_inventory_copy(plan)?;
        write_build_json(&run_dir.join("license-inventory.json"), &inventory)?;
        let closure_license_count = closure_licenses.len();
        write_build_json(
            &run_dir.join("closure-license-inventory.json"),
            &json!({"entries": closure_licenses, "count": closure_license_count}),
        )?;
        let manifest_count = manifest.len();
        write_build_json(
            &run_dir.join("closure.json"),
            &json!({"entries": manifest, "count": manifest_count}),
        )?;
        disk.check()?;
        let attestation = receipt::observe_attestation(&validated.resources, true, true);
        let binding = ReceiptBinding::from_json(spec);
        let receipt = receipt::build_receipt(
            &binding,
            ReceiptInput {
                status: EnvironmentBuilderStatus::Succeeded,
                store_path: &root,
                output_sha256: &output_sha,
                log_ref: "build.log",
                attestation: attestation.clone(),
                blockers: Vec::new(),
                duration_ms: started.elapsed().as_millis() as u64,
                sbom_sha256: &validated.frozen_sbom_sha256,
            },
        );
        write_build_json(
            &run_dir.join("result.json"),
            &serde_json::to_value(&receipt).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot encode the receipt: {error}"),
                )
            })?,
        )?;
        let evidence = json!({
            "schemaVersion": super::util::SCHEMA_VERSION,
            "status": "SUCCEEDED",
            "specSha256": get_str(spec, "specSha256"),
            "planSha256": get_str(spec, "planSha256"),
            "environmentDigest": validated.environment_digest,
            "outputSha256": output_sha,
            "storePath": root,
            "closureEntries": manifest.len(),
            "frozenSbomSha256": &validated.frozen_sbom_sha256,
            "sbomDocumentSha256": &sbom_document_sha,
            "licenseInventorySha256": inventory.get("inventorySha256").cloned().unwrap_or(Value::Null),
            "nixVersion": get_str(spec, "nixVersion"),
            "devenvVersion": get_str(spec, "devenvVersion"),
            "sandboxAttestation": attestation,
            "createdAt": now_rfc3339(),
        });
        write_build_json(&run_dir.join("builder-evidence.json"), &evidence)?;
        println!(
            "{}",
            super::util::json_spaced_ascii(&receipt).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot serialize the receipt: {error}"),
                )
            })?
        );
        Ok(())
    })();
    if let Err(error) = &result {
        write_build_failure(
            &run_dir,
            spec_for_failure.as_ref(),
            error,
            started,
            None,
            budget.as_ref(),
        );
    }
    result
}

pub fn validate_install_cli(args: &[String]) -> Result<(), String> {
    parse_operation_args(args)
        .map(|_| ())
        .map_err(|error| error.message)
}

/// Install one bounded nixpkgs package into the persistent realised store and
/// emit deterministic tool metadata. The frozen plan/spec are validated
/// unchanged; Core layers the result into a new immutable revision.
pub fn install(args: &[String]) -> Result<(), EnvironmentError> {
    let started = Instant::now();
    let parsed = parse_operation_args(args)?;
    let request = request::load_request(&parsed.request)?;
    let source_workspace =
        request::workspace(&request, parsed.workspace.as_deref().map(Path::new))?;
    let run_dir = request::run_dir(&request, parsed.output.as_deref().map(Path::new))?;
    (|| {
        let validated = validate_request(&request, &source_workspace)?;
        policy::validate_fetch_policy(&request, &validated.plan, "install")?;
        let install_value = request.install_tool.as_ref().ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "the install request has no tool request",
            )
        })?;
        let install_request: crate::planning::environment_revision::InstallToolRequest =
            serde_json::from_value(install_value.clone()).map_err(|_| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    "the install tool request is malformed",
                )
            })?;
        install_request.validate().map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                error.message,
            )
        })?;
        let policy_snapshot = policy::validate_spec_license_policy(&validated.spec)?;
        let attr = install_request.attr().to_owned();
        let pin = get_nixpkgs(&validated.plan)?;
        let workspace = run_dir.join("install-workspace");
        nix::prepare_workspace(&source_workspace, &workspace, true)?;
        nix::write_environment_files(&workspace, &validated.files)?;
        let network = request_network(&request)?;
        let offline = network == "none";
        let proxy = request.fetch_proxy.as_deref().filter(|_| !offline);
        let environment =
            nix::child_environment(&workspace, &run_dir, offline, &validated.resources, proxy);
        let timeout = std::time::Duration::from_secs(u64::from(validated.resources.timeout_secs));
        let mut log = BuildLog::new(&run_dir.join("install.log"))?;
        // Realise the frozen environment first so its shared store cache is
        // restored/verified before the package evaluation.
        let _root = nix::realize_environment(
            &workspace,
            &run_dir,
            offline,
            &validated.resources,
            timeout,
            &mut log,
            proxy,
            None,
        )?;
        let expression = metadata::package_metadata_expression(
            &pin,
            metadata::plan_platform(&validated.plan),
            &[(install_request.package.clone(), attr.clone())],
        )?;
        let observed = nix::nix_eval_json(
            &expression,
            &environment,
            timeout,
            &mut log,
            EnvironmentBlockerCode::EnvironmentPinMissing,
        )?;
        let raw = observed
            .as_array()
            .and_then(|values| values.first())
            .and_then(Value::as_object)
            .ok_or_else(|| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    "the package metadata evaluation returned no metadata",
                )
            })?;
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let license = raw
            .get("license")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let unfree = raw.get("unfree").and_then(Value::as_bool).ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "package metadata has no unfree flag",
            )
        })?;
        let store_path = raw
            .get("storePath")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if version.is_empty() || !store_path.starts_with("/nix/store/") {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                "the package metadata has no realised version/store path",
            ));
        }
        if !install_request.version.is_empty()
            && !metadata::version_constraint_matches(&install_request.version, &version)
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                format!(
                    "package {} observed version {} does not satisfy {}",
                    install_request.package, version, install_request.version
                ),
            ));
        }
        if unfree {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentUnfreeRequiresOwner,
                format!(
                    "package {} is unfree and dynamic tool installs require an exact owner override",
                    install_request.package
                ),
            ));
        }
        policy::validate_license_expression(&license, &policy_snapshot)?;
        // Realise the exact pinned package into the shared store. The
        // installable is an exact pinned flake reference, never an expression
        // or URL supplied by a caller.
        let installable = format!("{pin}#{attr}");
        nix::run_logged(
            &[
                "nix".to_owned(),
                "build".to_owned(),
                "--offline".to_owned(),
                "--no-link".to_owned(),
                "--print-out-paths".to_owned(),
                "--extra-experimental-features".to_owned(),
                "nix-command flakes".to_owned(),
                installable,
            ],
            &workspace,
            &environment,
            timeout,
            &mut log,
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            offline,
            &[],
            None,
        )?;
        let manifest = nix::closure_manifest(std::slice::from_ref(&store_path))?;
        let mut closure_paths: Vec<String> =
            manifest.iter().map(|entry| entry.path.clone()).collect();
        closure_paths.sort();
        closure_paths.dedup();
        let closure_sha256 = nix::closure_manifest_sha256(&manifest)?;
        let attestation = receipt::observe_attestation(&validated.resources, true, true);
        let tool = crate::planning::environment_revision::InstalledEnvironmentTool {
            name: install_request.package.clone(),
            attr,
            version_constraint: install_request.version.clone(),
            version: version.clone(),
            license: license.clone(),
            unfree,
            store_path,
            closure_sha256,
            closure_paths,
            attribution: format!(
                "{} {} ({}) - installed from pinned nixpkgs {}",
                install_request.package, version, license, pin
            ),
            request_sha256: install_request.request_sha256(),
            sandbox_attestation: attestation,
        };
        tool.validate()?;
        write_json(&run_dir.join("install-result.json"), &tool, 0o600).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot write the installed tool result: {error}"),
            )
        })?;
        let evidence = json!({
            "schemaVersion": super::util::SCHEMA_VERSION,
            "status": "INSTALLED",
            "specSha256": get_str(&validated.spec, "specSha256"),
            "environmentRevision": tool.request_sha256,
            "storePath": tool.store_path,
            "durationMs": started.elapsed().as_millis() as u64,
            "createdAt": now_rfc3339(),
        });
        write_json(&run_dir.join("builder-evidence.json"), &evidence, 0o600).ok();
        println!(
            "{}",
            super::util::json_spaced_ascii(&tool).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot serialize the installed tool result: {error}"),
                )
            })?
        );
        Ok(())
    })()
}

fn get_nixpkgs(plan: &Value) -> Result<String, EnvironmentError> {
    plan.get("nix")
        .and_then(|nix| nix.get("nixpkgs"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                "the plan has no pinned nixpkgs",
            )
        })
}

/// Preflight the `check` CLI so malformed flags produce argparse-like usage
/// instead of a JSON builder failure.
pub fn validate_check_cli(args: &[String]) -> Result<(), String> {
    parse_check_args(args)
        .map(|_| ())
        .map_err(|error| error.message)
}

pub fn validate_operation_cli(args: &[String]) -> Result<(), String> {
    parse_operation_args(args)
        .map(|_| ())
        .map_err(|error| error.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_environment_workspace_matches_the_build_workspace_path() {
        let run_dir = Path::new("/cache");
        assert_eq!(
            frozen_environment_workspace(run_dir),
            run_dir.join("workspace"),
            "check must realize the environment at the build path; a distinct check-workspace path changes the devenv derivation hash"
        );
        assert_ne!(
            frozen_environment_workspace(run_dir),
            run_dir.join("check-workspace")
        );
    }

    #[test]
    fn check_args_are_last_wins_and_unknown_flags_fail() {
        let parsed = parse_check_args(&[
            "--request".to_owned(),
            "a.json".to_owned(),
            "--workspace".to_owned(),
            "/tmp".to_owned(),
            "--request".to_owned(),
            "b.json".to_owned(),
        ])
        .unwrap();
        assert_eq!(parsed.request, "b.json");
        assert_eq!(parsed.workspace.as_deref(), Some("/tmp"));
        assert!(parse_check_args(&["--unknown".to_owned(), "x".to_owned()]).is_err());
        assert!(parse_check_args(&["--request".to_owned()]).is_err());
        assert!(
            parse_check_args(&[
                "--request".to_owned(),
                "--workspace".to_owned(),
                "/tmp".to_owned(),
            ])
            .is_err()
        );
    }
}
