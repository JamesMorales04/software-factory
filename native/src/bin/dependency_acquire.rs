//! Credential-free dependency acquisition entrypoint.
//!
//! This binary runs inside the dedicated dependency image with only the
//! workspace volume mounted. It validates the selected adapter, the
//! allowlisted registry and exact lockfile/manifest digest, runs the trusted
//! adapter acquisition commands in a private staging directory, writes
//! deterministic SBOM/license/advisory evidence, and promotes the vendor tree
//! atomically. It never executes project build scripts or receives provider,
//! registry or cloud credentials.

use std::path::PathBuf;

use factory_native::dependencies::DEFAULT_ALLOWED_REGISTRIES;
use factory_native::dependency_broker::{
    self, ADVISORY_FILE, AdapterEvidenceProducer, DependencyAcquisitionEvidence,
    DependencyAcquisitionRequest, DependencyEvidenceFile, EVIDENCE_DIR, LICENSE_FILE,
    ProcessCommandRunner, SBOM_FILE, validate_adapter_lockfile_sources,
};
use factory_native::dependency_service::DependencyAcquireReceipt;
use factory_native::manifest_adapters::{
    adapter as manifest_adapter, adapter_commands, is_known_adapter, is_safe_relative_path,
    matches_adapter_lockfile, matches_adapter_manifest,
};

struct Args {
    root: PathBuf,
    adapter: String,
    workdir: String,
    lockfile: String,
    lockfile_sha256: String,
    vendor: String,
    registry: String,
}

fn main() {
    match run() {
        Ok(receipt) => {
            match serde_json::to_writer(std::io::stdout(), &receipt) {
                Ok(()) => {}
                Err(error) => fail(&format!("cannot encode dependency receipt: {error}")),
            }
            println!();
        }
        Err(error) => fail(&error),
    }
}

fn fail(message: &str) -> ! {
    let message = factory_native::telemetry::redact(message);
    eprintln!(
        "factory-dependency-acquire: {}",
        message.chars().take(2_000).collect::<String>()
    );
    std::process::exit(1);
}

fn run() -> Result<DependencyAcquireReceipt, String> {
    let args = parse_args(std::env::args().skip(1))?;
    let adapter = manifest_adapter(&args.adapter)
        .ok_or_else(|| format!("unknown dependency adapter `{}`", args.adapter))?;
    if adapter.kind != "dependencies" {
        return Err("dependency adapter does not support brokered acquisition".into());
    }
    if !is_known_adapter(&args.adapter) {
        return Err("dependency adapter is unknown".into());
    }
    if !adapter.registries.iter().any(|candidate| {
        factory_native::dependencies::registry_allowed(
            &args.registry,
            std::slice::from_ref(candidate),
        )
    }) {
        return Err("dependency registry is not in the adapter allowlist".into());
    }
    if !DEFAULT_ALLOWED_REGISTRIES
        .iter()
        .any(|registry| registry.trim().eq_ignore_ascii_case(args.registry.trim()))
    {
        return Err("dependency registry is not in the image allowlist".into());
    }
    if !is_safe_relative_path(&args.lockfile)
        || !(matches_adapter_lockfile(adapter, &args.lockfile)
            || matches_adapter_manifest(adapter, &args.lockfile))
    {
        return Err("--lockfile must be a safe adapter lockfile/manifest path".into());
    }
    if !is_safe_relative_path(&args.vendor) {
        return Err("--vendor must be a safe relative path".into());
    }
    let (fetch_command, vendor_command, _) =
        adapter_commands(&args.adapter, &args.lockfile, &args.vendor)?;
    let allowed = adapter.registries.clone();
    let lockfile_path = lockfile_path(&args.root, &args.workdir, &args.lockfile)?;
    let lockfile = std::fs::read(&lockfile_path)
        .map_err(|error| format!("dependency lockfile is unavailable: {error}"))?;
    validate_adapter_lockfile_sources(&args.adapter, &lockfile, &allowed)?;
    let program_token = if adapter.program.is_empty() {
        return Err("dependency adapter has no trusted tool program".into());
    } else {
        adapter.program.clone()
    };
    let program_path = std::env::var("FACTORY_DEPENDENCY_TOOL")
        .or_else(|_| std::env::var("FACTORY_DEPENDENCY_CARGO"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            if program_token == "cargo" {
                PathBuf::from("/usr/local/cargo/bin/cargo")
            } else {
                PathBuf::from(format!("/usr/local/bin/{program_token}"))
            }
        });
    let rustup_home = std::env::var("FACTORY_DEPENDENCY_RUSTUP_HOME")
        .ok()
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from("/usr/local/rustup")).filter(|path| path.is_dir()));
    let runner = ProcessCommandRunner::for_adapter(
        &args.adapter,
        program_path,
        if args.adapter == "cargo" {
            rustup_home
        } else {
            None
        },
    )
    .map_err(|error| format!("dependency toolchain is unavailable: {error}"))?;
    let request = DependencyAcquisitionRequest {
        root: args.root,
        workdir: args.workdir,
        adapter: args.adapter.clone(),
        lockfile_path: args.lockfile,
        lockfile_sha256: args.lockfile_sha256,
        vendor_path: args.vendor,
        fetch_command,
        vendor_command,
    };
    let evidence_producer = AdapterEvidenceProducer::new(args.adapter.clone())?;
    let evidence = dependency_broker::acquire(&request, &runner, &evidence_producer)
        .map_err(|error| format!("dependency acquisition failed: {error}"))?;
    receipt(&request, &evidence)
}

fn lockfile_path(root: &std::path::Path, workdir: &str, lockfile: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let lockfile = std::path::Path::new(lockfile);
    if lockfile.is_absolute()
        || lockfile
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("--lockfile must be a safe relative path".into());
    }
    if workdir.is_empty() || workdir == "." {
        return Ok(root.join(lockfile));
    }
    let workdir = std::path::Path::new(workdir);
    if workdir.is_absolute()
        || workdir
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("--workdir must be a safe relative path".into());
    }
    Ok(root.join(workdir).join(lockfile))
}

fn receipt(
    request: &DependencyAcquisitionRequest,
    evidence: &DependencyAcquisitionEvidence,
) -> Result<DependencyAcquireReceipt, String> {
    let image = std::env::var("FACTORY_DEPENDENCY_IMAGE").unwrap_or_else(|_| "unknown".into());
    let file = |name: &str| -> Result<(String, String), String> {
        let path = format!("{EVIDENCE_DIR}/{name}");
        let sha256 = evidence_sha(&evidence.evidence, &path)
            .ok_or_else(|| format!("dependency evidence {name} is missing"))?;
        Ok((format!("{}/{path}", request.vendor_path), sha256))
    };
    let (sbom_path, sbom_sha256) = file(SBOM_FILE)?;
    let (license_path, license_sha256) = file(LICENSE_FILE)?;
    let (advisory_path, advisory_sha256) = file(ADVISORY_FILE)?;
    Ok(DependencyAcquireReceipt {
        image,
        adapter: request.adapter.clone(),
        lockfile_sha256: evidence.lockfile_sha256.clone(),
        vendor_sha256: evidence.vendor_sha256.clone(),
        vendor_entries: evidence.vendor_entries,
        sbom_path,
        sbom_sha256,
        license_path,
        license_sha256,
        advisory_path,
        advisory_sha256,
        staging_cleaned: evidence.staging_cleaned,
    })
}

fn evidence_sha(evidence: &[DependencyEvidenceFile], path: &str) -> Option<String> {
    evidence
        .iter()
        .find(|file| file.path == path)
        .map(|file| file.sha256.clone())
}

fn parse_args<I>(mut arguments: I) -> Result<Args, String>
where
    I: Iterator<Item = String>,
{
    let mut args = Args {
        root: PathBuf::from("/workspace"),
        adapter: String::new(),
        workdir: ".".into(),
        lockfile: String::new(),
        lockfile_sha256: String::new(),
        vendor: "vendor".into(),
        registry: DEFAULT_ALLOWED_REGISTRIES[0].to_string(),
    };
    let mut adapter_set = false;
    let mut lockfile_set = false;
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} requires a value"))
        };
        match argument.as_str() {
            "--root" => args.root = PathBuf::from(value()?),
            "--adapter" => {
                args.adapter = value()?.trim().to_ascii_lowercase();
                adapter_set = true;
            }
            "--workdir" => args.workdir = value()?,
            "--lockfile" => {
                args.lockfile = value()?;
                lockfile_set = true;
            }
            "--lockfile-sha256" => args.lockfile_sha256 = value()?,
            "--vendor" => args.vendor = value()?,
            "--registry" => args.registry = value()?,
            other => return Err(format!("unsupported argument {other:?}")),
        }
    }
    if !adapter_set || !is_known_adapter(&args.adapter) {
        return Err("--adapter must name a known dependency adapter".into());
    }
    if !lockfile_set {
        let adapter = manifest_adapter(&args.adapter)
            .ok_or_else(|| "unknown dependency adapter".to_string())?;
        args.lockfile = adapter
            .lockfiles
            .first()
            .or_else(|| adapter.manifest_files.first())
            .cloned()
            .ok_or_else(|| "adapter has no default lockfile".to_string())?;
    }
    if args.lockfile_sha256.len() != 64
        || !args
            .lockfile_sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("--lockfile-sha256 must be a SHA-256 hex digest".into());
    }
    if !args.root.is_absolute() {
        return Err("--root must be an absolute path".into());
    }
    if args.workdir.is_empty() {
        args.workdir = ".".into();
    }
    if args.registry.trim().is_empty() {
        return Err("--registry is required".into());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Result<Args, String> {
        parse_args(values.iter().map(|value| (*value).to_string()))
    }

    #[test]
    fn arguments_are_strict_and_adapter_driven() {
        assert!(
            args(&[
                "--adapter",
                "cargo",
                "--lockfile-sha256",
                &"a".repeat(64),
                "--lockfile",
                "Cargo.lock",
                "--registry",
                "sparse+https://index.crates.io/",
            ])
            .is_ok()
        );
        assert!(
            args(&[
                "--adapter",
                "pnpm",
                "--lockfile-sha256",
                &"a".repeat(64),
                "--lockfile",
                "pnpm-lock.yaml",
            ])
            .is_ok()
        );
        assert!(args(&["--lockfile-sha256", &"a".repeat(64)]).is_err());
        assert!(args(&["--adapter", "unknown", "--lockfile-sha256", &"a".repeat(64)]).is_err());
        assert!(args(&["--adapter", "cargo", "--lockfile-sha256", "short"]).is_err());
        assert!(
            args(&[
                "--adapter",
                "cargo",
                "--lockfile-sha256",
                &"a".repeat(64),
                "--unknown",
                "x"
            ])
            .is_err()
        );
        assert!(
            args(&[
                "--adapter",
                "cargo",
                "--lockfile-sha256",
                &"a".repeat(64),
                "--lockfile"
            ])
            .is_err()
        );
        assert!(
            args(&[
                "--adapter",
                "cargo",
                "--lockfile-sha256",
                &"a".repeat(64),
                "--root",
                "relative"
            ])
            .is_err()
        );
    }

    #[test]
    fn a_registry_outside_the_adapter_allowlist_is_rejected() {
        let parsed = args(&[
            "--adapter",
            "cargo",
            "--lockfile-sha256",
            &"a".repeat(64),
            "--lockfile",
            "Cargo.lock",
            "--registry",
            "https://example.invalid/index",
        ])
        .unwrap();
        let adapter = manifest_adapter(&parsed.adapter).unwrap();
        assert!(
            !adapter
                .registries
                .iter()
                .any(|candidate| candidate == &parsed.registry)
        );
    }

    #[test]
    fn default_bounds_match_the_service_contract() {
        assert!(
            factory_native::dependency_service::MAX_DEPENDENCY_TIMEOUT.as_secs()
                >= dependency_broker::COMMAND_TIMEOUT.as_secs()
        );
        assert_eq!(SBOM_FILE, "sbom.cdx.json");
        assert_eq!(LICENSE_FILE, "licenses.json");
        assert_eq!(ADVISORY_FILE, "advisories.json");
    }
}
