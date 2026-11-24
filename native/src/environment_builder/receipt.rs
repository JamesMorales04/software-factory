//! Environment build receipt and sandbox attestation.
//!
//! Port of `deploy/environment-builder/environment_builder/receipt.py`. The
//! attestation observes only what is visible inside the builder container; it
//! is defense in depth, not provenance. The broker still performs the
//! authoritative named-volume inspection on the product path.

use std::fs;
use std::path::Path;

use crate::planning::environment::{
    EnvironmentBlocker, EnvironmentBuildReceipt, EnvironmentBuilderStatus, EnvironmentSpec,
    ResourceLimits, SandboxAttestation,
};

use super::util::{BUILDER_POLICY_REVISION, SCHEMA_VERSION, is_sha256, now_rfc3339, receipt_id};

pub const ALLOWED_MOUNT_PREFIXES: &[&str] = &[
    "/",
    "/proc",
    "/sys",
    "/dev",
    "/etc/hosts",
    "/etc/hostname",
    "/etc/resolv.conf",
    "/tmp",
    "/var/tmp",
    "/run",
    "/home/factory",
    "/inputs/workspace",
    "/cache",
    "/nix",
    "/output",
];
pub const AUTHORIZED_PROJECT_OR_CACHE_MOUNTS: &[&str] = &["/inputs/workspace", "/cache", "/nix"];
pub const PODMAN_VOLUME_ROOT: &str = "/var/lib/containers/storage/volumes/";
pub const CONTAINER_RUNTIME_FILE_PREFIX: &str = "/var/lib/containers/storage/overlay-containers/";
pub const NESTED_VOLUME_FILESYSTEMS: &[&str] = &["btrfs", "xfs", "ext4", "overlay", "squashfs"];

const CONTAINER_RUNTIME_FILES: &[(&str, &str)] = &[
    ("/etc/hosts", "hosts"),
    ("/etc/hostname", "hostname"),
    ("/etc/resolv.conf", "resolv.conf"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountInfo {
    pub mount_id: i64,
    pub parent_id: i64,
    pub root: String,
    pub mount_point: String,
    pub source: String,
    pub fstype: String,
}

/// The exact spec fields a receipt binds. Values come from the frozen
/// `EnvironmentSpec`; a failure receipt before validation uses the empty
/// defaults, exactly like the Python builder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReceiptBinding {
    pub spec_sha256: String,
    pub platform: String,
    pub builder_image: String,
    pub builder_image_digest: String,
    pub sbom_sha256: String,
}

impl ReceiptBinding {
    pub fn from_spec(spec: &EnvironmentSpec) -> Self {
        Self {
            spec_sha256: spec.spec_sha256.clone(),
            platform: spec.platform.clone(),
            builder_image: spec.builder_image.clone(),
            builder_image_digest: spec.builder_image_digest.clone(),
            sbom_sha256: spec.sbom_sha256.clone(),
        }
    }

    pub fn from_json(spec: &serde_json::Value) -> Self {
        Self {
            spec_sha256: json_string(spec, "specSha256"),
            platform: json_string(spec, "platform"),
            builder_image: json_string(spec, "builderImage"),
            builder_image_digest: json_string(spec, "builderImageDigest"),
            sbom_sha256: json_string(spec, "sbomSha256"),
        }
    }
}

fn json_string(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub struct ReceiptInput<'a> {
    pub status: EnvironmentBuilderStatus,
    pub store_path: &'a str,
    pub output_sha256: &'a str,
    pub log_ref: &'a str,
    pub attestation: SandboxAttestation,
    pub blockers: Vec<EnvironmentBlocker>,
    pub duration_ms: u64,
    pub sbom_sha256: &'a str,
}

/// Build one receipt bound to the exact frozen spec identity.
pub fn build_receipt(binding: &ReceiptBinding, input: ReceiptInput<'_>) -> EnvironmentBuildReceipt {
    let bound_sbom = if is_sha256(input.sbom_sha256) {
        input.sbom_sha256.to_owned()
    } else {
        binding.sbom_sha256.clone()
    };
    EnvironmentBuildReceipt {
        schema_version: SCHEMA_VERSION,
        receipt_id: receipt_id(),
        spec_sha256: binding.spec_sha256.clone(),
        platform: binding.platform.clone(),
        builder_image: binding.builder_image.clone(),
        builder_image_digest: binding.builder_image_digest.clone(),
        builder_policy_revision: BUILDER_POLICY_REVISION.to_owned(),
        status: input.status,
        store_path: input.store_path.to_owned(),
        output_sha256: if is_sha256(input.output_sha256) {
            input.output_sha256.to_owned()
        } else {
            String::new()
        },
        sbom_sha256: bound_sbom,
        log_ref: input.log_ref.to_owned(),
        sandbox_attestation: input.attestation,
        blockers: input.blockers,
        duration_ms: input.duration_ms,
        created_at: now_rfc3339(),
    }
}

/// Parse `/proc/self/mountinfo`. A malformed line or an empty document makes
/// the whole observation incomplete; the caller must fail closed.
pub fn parse_mountinfo(text: &str) -> (Vec<MountInfo>, bool) {
    let mut entries = Vec::new();
    let mut complete = !text.is_empty();
    for line in text.lines() {
        let Some((before, after)) = line.split_once(" - ") else {
            complete = false;
            continue;
        };
        let fields: Vec<&str> = before.split(' ').collect();
        let post: Vec<&str> = after.split(' ').collect();
        if fields.len() < 5 || post.len() < 2 {
            complete = false;
            continue;
        }
        let (Ok(mount_id), Ok(parent_id)) = (fields[0].parse::<i64>(), fields[1].parse::<i64>())
        else {
            complete = false;
            continue;
        };
        entries.push(MountInfo {
            mount_id,
            parent_id,
            root: fields[3].to_owned(),
            mount_point: fields[4].to_owned(),
            source: post[1].to_owned(),
            fstype: post[0].to_owned(),
        });
    }
    let has_entries = !entries.is_empty();
    (entries, complete && has_entries)
}

fn read_mountinfo() -> (Vec<MountInfo>, bool) {
    match fs::read("/proc/self/mountinfo") {
        Ok(bytes) => parse_mountinfo(&String::from_utf8_lossy(&bytes)),
        Err(_) => (Vec::new(), false),
    }
}

/// `pathlib.PurePath.parts` equivalent: an absolute path starts with `/`, `.`
/// components are dropped and `..` is preserved so traversal can be rejected.
fn path_parts(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    if value.starts_with('/') {
        parts.push("/".to_owned());
    }
    for part in value.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        parts.push(part.to_owned());
    }
    parts
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".."
}

fn podman_volume_source(source: &str) -> bool {
    let Some(remainder) = source.strip_prefix(PODMAN_VOLUME_ROOT) else {
        return false;
    };
    let parts: Vec<&str> = remainder
        .trim_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let shape = parts.len() == 1 || (parts.len() == 2 && parts[1] == "_data");
    shape
        && parts
            .first()
            .is_some_and(|name| valid_name(name) && !name.contains('\\') && !name.contains('\0'))
}

fn engine_storage_prefix(root: &str) -> Option<String> {
    let parts = path_parts(root);
    for index in 0..parts.len().saturating_sub(5) {
        if parts[index] == "containers"
            && parts[index + 1] == "storage"
            && parts[index + 2] == "volumes"
            && valid_name(&parts[index + 3])
            && parts[index + 4] == "_data"
            && parts[index + 5] == "storage"
            && index + 6 < parts.len()
        {
            let body = parts[1..index + 6].join("/");
            return Some(format!("/{body}/"));
        }
    }
    None
}

fn nested_volume_root(root: &str, engine_root: Option<&str>) -> bool {
    let Some(engine_root) = engine_root else {
        return false;
    };
    let Some(remainder) = root.strip_prefix(engine_root) else {
        return false;
    };
    let parts: Vec<&str> = remainder
        .trim_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    parts.len() == 3 && parts[0] == "volumes" && valid_name(parts[1]) && parts[2] == "_data"
}

fn nested_container_root(root: &str, engine_root: Option<&str>) -> bool {
    let Some(engine_root) = engine_root else {
        return false;
    };
    let Some(remainder) = root.strip_prefix(engine_root) else {
        return false;
    };
    let parts: Vec<&str> = remainder
        .trim_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    (parts.len() == 3 && parts[0] == "vfs" && parts[1] == "dir" && valid_name(parts[2]))
        || (parts.len() == 3
            && parts[0] == "overlay"
            && valid_name(parts[1])
            && parts[2] == "merged")
}

fn authorized_volume_source(
    source: &str,
    root: &str,
    fstype: &str,
    engine_root: Option<&str>,
    parent_id: i64,
    root_mount_id: Option<i64>,
) -> bool {
    if podman_volume_source(source) {
        return true;
    }
    let Some(root_mount_id) = root_mount_id else {
        return false;
    };
    source.starts_with("/dev/")
        && NESTED_VOLUME_FILESYSTEMS.contains(&fstype)
        && parent_id == root_mount_id
        && nested_volume_root(root, engine_root)
}

fn overlay_container_runtime_file_source(source: &str, expected: &str) -> bool {
    let parts = path_parts(source);
    if parts.iter().any(|part| part == "..") {
        return false;
    }
    let prefix = path_parts(CONTAINER_RUNTIME_FILE_PREFIX);
    if parts.len() <= prefix.len() || parts[..prefix.len()] != prefix[..] {
        return false;
    }
    let remainder = &parts[prefix.len()..];
    remainder.len() == 3
        && valid_name(&remainder[0])
        && remainder[1] == "userdata"
        && remainder[2] == expected
}

fn nested_container_runtime_file_root(root: &str, expected: &str) -> bool {
    let parts = path_parts(root);
    parts.len() == 7
        && parts[0] == "/"
        && parts[1] == "containers"
        && parts[2] == "storage"
        && parts[3] == "vfs-containers"
        && valid_name(&parts[4])
        && parts[5] == "userdata"
        && parts[6] == expected
}

fn container_runtime_file_source(
    source: &str,
    root: &str,
    fstype: &str,
    expected: &str,
    parent_id: i64,
    root_mount_id: Option<i64>,
) -> bool {
    if overlay_container_runtime_file_source(source, expected) {
        return true;
    }
    let Some(root_mount_id) = root_mount_id else {
        return false;
    };
    source == "tmpfs"
        && fstype == "tmpfs"
        && parent_id == root_mount_id
        && nested_container_runtime_file_root(root, expected)
}

fn runtime_file_for(target: &str) -> Option<&'static str> {
    CONTAINER_RUNTIME_FILES
        .iter()
        .find(|(mount, _)| *mount == target)
        .map(|(_, expected)| *expected)
}

fn matches_prefix(target: &str, prefix: &str) -> bool {
    target == prefix || target.starts_with(&format!("{prefix}/"))
}

fn safe_system_mount(
    target: &str,
    source: &str,
    fstype: &str,
    root: &str,
    engine_root: Option<&str>,
    parent_id: i64,
    root_mount_id: Option<i64>,
) -> bool {
    if let Some(expected) = runtime_file_for(target) {
        return container_runtime_file_source(
            source,
            root,
            fstype,
            expected,
            parent_id,
            root_mount_id,
        );
    }
    if target == "/" {
        if matches!(fstype, "overlay" | "rootfs" | "squashfs")
            && (matches!(source, "overlay" | "rootfs" | "/dev/root") || source.starts_with("/dev/"))
        {
            return true;
        }
        return source.starts_with("/dev/")
            && NESTED_VOLUME_FILESYSTEMS.contains(&fstype)
            && nested_container_root(root, engine_root);
    }
    if target == "/proc" || target.starts_with("/proc/") {
        return source == "proc" && fstype == "proc";
    }
    if target == "/sys/fs/cgroup" {
        return matches!(source, "cgroup" | "cgroup2") && matches!(fstype, "cgroup" | "cgroup2");
    }
    if target == "/sys" || target.starts_with("/sys/") {
        return source == "sysfs" && fstype == "sysfs";
    }
    if target == "/dev" {
        return matches!(source, "tmpfs" | "devtmpfs" | "udev")
            && matches!(fstype, "tmpfs" | "devtmpfs");
    }
    if target == "/dev/pts" {
        return source == "devpts" && fstype == "devpts";
    }
    if target == "/dev/shm" {
        return matches!(source, "shm" | "tmpfs") && fstype == "tmpfs";
    }
    if target == "/dev/mqueue" {
        return source == "mqueue" && fstype == "mqueue";
    }
    if target == "/run" || target.starts_with("/run/") {
        return source == "tmpfs" && fstype == "tmpfs";
    }
    if target == "/tmp" || target.starts_with("/tmp/") {
        return authorized_volume_source(
            source,
            root,
            fstype,
            engine_root,
            parent_id,
            root_mount_id,
        ) || (source == "tmpfs" && fstype == "tmpfs");
    }
    if target == "/var/tmp" || target.starts_with("/var/tmp/") {
        return source == "tmpfs" && fstype == "tmpfs";
    }
    if target == "/home/factory" || target.starts_with("/home/factory/") {
        return source == "tmpfs" && fstype == "tmpfs";
    }
    if target == "/output" || target.starts_with("/output/") {
        return authorized_volume_source(
            source,
            root,
            fstype,
            engine_root,
            parent_id,
            root_mount_id,
        ) || (source == "tmpfs" && fstype == "tmpfs");
    }
    false
}

pub fn mounts_authorized(mounts: &[MountInfo]) -> bool {
    let root_mount = mounts.iter().find(|mount| mount.mount_point == "/");
    let root_mount_id = root_mount.map(|mount| mount.mount_id);
    let engine_root = root_mount.and_then(|mount| engine_storage_prefix(&mount.root));
    for mount in mounts {
        let source = mount.source.as_str();
        let target = mount.mount_point.as_str();
        if AUTHORIZED_PROJECT_OR_CACHE_MOUNTS.contains(&target)
            || target.starts_with("/inputs/workspace/")
        {
            if !authorized_volume_source(
                source,
                &mount.root,
                &mount.fstype,
                engine_root.as_deref(),
                mount.parent_id,
                root_mount_id,
            ) {
                return false;
            }
            continue;
        }
        if target == "/"
            || ALLOWED_MOUNT_PREFIXES
                .iter()
                .any(|prefix| matches_prefix(target, prefix))
        {
            if !safe_system_mount(
                target,
                source,
                &mount.fstype,
                &mount.root,
                engine_root.as_deref(),
                mount.parent_id,
                root_mount_id,
            ) {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

pub fn mount_attestation(mounts: &[MountInfo], complete: bool) -> bool {
    complete && !mounts.is_empty() && mounts_authorized(mounts)
}

/// Observe the builder's own runtime controls.
pub fn observe_attestation(
    resources: &ResourceLimits,
    sandbox_observed: bool,
    no_secrets: bool,
) -> SandboxAttestation {
    // `geteuid` is a thread-safe libc query with no pointer arguments.
    let uid = unsafe { libc::geteuid() };
    let (mounts, mountinfo_complete) = read_mountinfo();
    let no_host_mount = mount_attestation(&mounts, mountinfo_complete);
    let no_host_socket = ![
        "/var/run/docker.sock",
        "/run/podman/podman.sock",
        "/run/containers/storage/overlay-containers",
    ]
    .iter()
    .any(|socket| Path::new(socket).exists());
    SandboxAttestation {
        non_root: uid != 0,
        no_secrets,
        no_host_network: !default_route(),
        no_host_socket,
        no_host_mount,
        sandbox: sandbox_observed,
        impure: false,
        bounded_resources: bounded_cgroup(resources),
    }
}

fn default_route() -> bool {
    for route in ["/proc/net/route", "/proc/net/ipv6_route"] {
        let Ok(bytes) = fs::read(route) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        if route == "/proc/net/route" {
            for line in lines.iter().skip(1) {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.len() >= 2 && fields[1] == "00000000" && fields[0] != "lo" {
                    return true;
                }
            }
        }
        if route == "/proc/net/ipv6_route" {
            for line in lines {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.len() >= 10
                    && fields[0] == "00000000000000000000000000000000"
                    && fields.last() != Some(&"lo")
                {
                    return true;
                }
            }
        }
    }
    false
}

fn read_cgroup(name: &str) -> Option<String> {
    for base in ["/sys/fs/cgroup", "/sys/fs/cgroup/unified"] {
        let path = Path::new(base).join(name);
        if path.exists() {
            match fs::read_to_string(&path) {
                Ok(value) => return Some(value.trim().to_owned()),
                Err(_) => continue,
            }
        }
    }
    None
}

/// Return true only when every observed cgroup bound is at or below plan.
pub fn limits_within_plan(
    cpu_quota: u64,
    cpu_period: u64,
    memory_limit: u64,
    pids_limit: u64,
    resources: &ResourceLimits,
) -> bool {
    let memory_bound =
        memory_limit > 0 && memory_limit <= u64::from(resources.memory_mib) * 1024 * 1024;
    let pids_bound = pids_limit > 0 && pids_limit <= u64::from(resources.pids);
    let cpu_bound = cpu_quota > 0
        && cpu_period > 0
        && (cpu_quota as f64 / cpu_period as f64) <= f64::from(resources.cpu);
    memory_bound && pids_bound && cpu_bound
}

fn bounded_cgroup(resources: &ResourceLimits) -> bool {
    let memory = read_cgroup("memory.max");
    let pids = read_cgroup("pids.max");
    let cpu = read_cgroup("cpu.max");
    let (Some(memory), Some(pids), Some(cpu)) = (memory, pids, cpu) else {
        return false;
    };
    if memory == "max" || pids == "max" || cpu == "max" {
        return false;
    }
    let Ok(memory_limit) = memory.parse::<u64>() else {
        return false;
    };
    let Ok(pids_limit) = pids.parse::<u64>() else {
        return false;
    };
    let parts: Vec<&str> = cpu.split_whitespace().take(2).collect();
    let (Some(quota), Some(period)) = (parts.first(), parts.get(1)) else {
        return false;
    };
    let (Ok(cpu_quota), Ok(cpu_period)) = (quota.parse::<u64>(), period.parse::<u64>()) else {
        return false;
    };
    limits_within_plan(cpu_quota, cpu_period, memory_limit, pids_limit, resources)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::environment::EnvironmentBlockerCode;

    const VOLUME: &str = "/var/lib/containers/storage/volumes/factory-env-test/_data";

    fn mount(
        source: &str,
        target: &str,
        fstype: &str,
        root: &str,
        mount_id: i64,
        parent_id: i64,
    ) -> MountInfo {
        MountInfo {
            mount_id,
            parent_id,
            root: root.to_owned(),
            mount_point: target.to_owned(),
            source: source.to_owned(),
            fstype: fstype.to_owned(),
        }
    }

    fn simple(source: &str, target: &str, fstype: &str) -> MountInfo {
        mount(source, target, fstype, "", 100, 1)
    }

    fn nested_engine_root() -> &'static str {
        "/@home/dev/.local/share/containers/storage/volumes/engine/_data/storage/"
    }

    fn nested_mounts(extra: Option<MountInfo>) -> Vec<MountInfo> {
        let engine = nested_engine_root();
        let root = mount(
            "/dev/nvme0n1p2",
            "/",
            "btrfs",
            &format!("{engine}vfs/dir/abc123"),
            2145,
            2100,
        );
        match extra {
            Some(extra) => vec![root, extra],
            None => vec![root],
        }
    }

    #[test]
    fn expected_volume_source_is_authorized_at_each_target() {
        for target in ["/inputs/workspace", "/cache", "/nix"] {
            assert!(
                mounts_authorized(&[simple(VOLUME, target, "ext4")]),
                "{target}"
            );
        }
    }

    #[test]
    fn safe_root_and_system_sources_are_authorized() {
        let mounts = vec![
            simple("overlay", "/", "overlay"),
            simple("proc", "/proc", "proc"),
            simple("sysfs", "/sys", "sysfs"),
            simple("cgroup2", "/sys/fs/cgroup", "cgroup2"),
            simple("devtmpfs", "/dev", "devtmpfs"),
            simple("devpts", "/dev/pts", "devpts"),
            simple("shm", "/dev/shm", "tmpfs"),
            simple("mqueue", "/dev/mqueue", "mqueue"),
            simple("tmpfs", "/run", "tmpfs"),
            simple("tmpfs", "/tmp", "tmpfs"),
            simple("tmpfs", "/home/factory", "tmpfs"),
            simple(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/hosts",
                "/etc/hosts",
                "ext4",
            ),
            simple(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/hostname",
                "/etc/hostname",
                "ext4",
            ),
            simple(
                "/var/lib/containers/storage/overlay-containers/abc/userdata/resolv.conf",
                "/etc/resolv.conf",
                "ext4",
            ),
        ];
        assert!(mounts_authorized(&mounts));
        assert!(mount_attestation(&mounts, true));
    }

    #[test]
    fn container_runtime_file_source_must_match_target() {
        let prefix = "/var/lib/containers/storage/overlay-containers/abc/userdata";
        assert!(!mounts_authorized(&[simple(
            &format!("{prefix}/config.json"),
            "/etc/hosts",
            "ext4"
        )]));
        assert!(!mounts_authorized(&[simple(
            &format!("{prefix}/hostname"),
            "/etc/hosts",
            "ext4"
        )]));
        assert!(!mounts_authorized(&[simple(
            "/etc/hosts",
            "/etc/hosts",
            "ext4"
        )]));
    }

    #[test]
    fn container_runtime_file_source_traversal_is_rejected() {
        let traversal =
            "/var/lib/containers/storage/overlay-containers/../../../../../root/userdata/hosts";
        assert!(!mounts_authorized(&[simple(
            traversal,
            "/etc/hosts",
            "ext4"
        )]));
        assert!(!mounts_authorized(&[simple(
            "/var/lib/containers/storage/overlay-containers/abc/../userdata/hosts",
            "/etc/hosts",
            "ext4",
        )]));
    }

    #[test]
    fn nested_vfs_named_volume_root_is_authorized() {
        let engine = nested_engine_root();
        let root = format!("{engine}volumes/factory-env-test/_data");
        for target in ["/inputs/workspace", "/cache", "/nix"] {
            assert!(
                mounts_authorized(&nested_mounts(Some(mount(
                    "/dev/nvme0n1p2",
                    target,
                    "btrfs",
                    &root,
                    2002,
                    2145,
                )))),
                "{target}"
            );
        }
        assert!(!mounts_authorized(&nested_mounts(Some(mount(
            "/dev/nvme0n1p2",
            "/cache",
            "btrfs",
            &format!("{engine}volumes/../root/_data"),
            2002,
            2145,
        )))));
        assert!(!mounts_authorized(&nested_mounts(Some(mount(
            "/dev/nvme0n1p2",
            "/cache",
            "btrfs",
            &root,
            2002,
            9999,
        )))));
        assert!(!mounts_authorized(&nested_mounts(Some(mount(
            "/tmp/factory-cache",
            "/cache",
            "btrfs",
            &root,
            2002,
            2145,
        )))));
    }

    #[test]
    fn shaped_host_binds_are_rejected() {
        let shaped_volume = "/host/export/storage/volumes/attacker/_data";
        assert!(!mounts_authorized(&[simple(
            "/dev/hostdisk",
            "/cache",
            "btrfs"
        )]));
        assert!(!mounts_authorized(&[mount(
            "/dev/hostdisk",
            "/cache",
            "btrfs",
            shaped_volume,
            2002,
            2145,
        )]));
        assert!(!mounts_authorized(&[simple("/tmp/factory", "/", "ext4")]));
    }

    #[test]
    fn nested_vfs_runtime_file_root_is_authorized() {
        for (target, name) in [
            ("/etc/hosts", "hosts"),
            ("/etc/hostname", "hostname"),
            ("/etc/resolv.conf", "resolv.conf"),
        ] {
            let root = format!("/containers/storage/vfs-containers/abc123/userdata/{name}");
            assert!(
                mounts_authorized(&nested_mounts(Some(mount(
                    "tmpfs", target, "tmpfs", &root, 2084, 2145,
                )))),
                "{target}"
            );
            assert!(!mounts_authorized(&nested_mounts(Some(mount(
                "tmpfs",
                target,
                "tmpfs",
                "/containers/storage/vfs-containers/abc123/userdata/config.json",
                2084,
                2145,
            )))));
        }
    }

    #[test]
    fn missing_or_incomplete_mountinfo_is_not_attested() {
        assert!(!mount_attestation(&[], false));
        assert!(!mount_attestation(&[], true));
        assert!(!mount_attestation(
            &[simple("overlay", "/", "overlay")],
            false
        ));
    }

    #[test]
    fn forbidden_sources_at_allowed_targets_are_rejected() {
        for target in ["/inputs/workspace", "/cache", "/nix"] {
            assert!(
                !mounts_authorized(&[simple("/root", target, "ext4")]),
                "{target}"
            );
        }
        for (target, fstype) in [
            ("/", "ext4"),
            ("/proc", "proc"),
            ("/sys", "sysfs"),
            ("/dev", "devtmpfs"),
            ("/run", "tmpfs"),
            ("/tmp", "tmpfs"),
            ("/home/factory", "tmpfs"),
        ] {
            assert!(
                !mounts_authorized(&[simple("/root", target, fstype)]),
                "{target}"
            );
        }
        assert!(!mounts_authorized(&[simple(VOLUME, "/", "ext4")]));
    }

    #[test]
    fn cgroup_limits_must_not_exceed_plan() {
        let resources = ResourceLimits::default();
        assert!(limits_within_plan(
            200_000,
            100_000,
            4096 * 1024 * 1024,
            512,
            &resources
        ));
        assert!(!limits_within_plan(
            800_000,
            100_000,
            4096 * 1024 * 1024,
            512,
            &resources
        ));
        assert!(!limits_within_plan(
            200_000,
            100_000,
            4097 * 1024 * 1024,
            512,
            &resources
        ));
        assert!(!limits_within_plan(
            200_000,
            100_000,
            4096 * 1024 * 1024,
            513,
            &resources
        ));
    }

    #[test]
    fn receipt_binds_the_exact_spec_and_sandbox() {
        let binding = ReceiptBinding {
            spec_sha256: "1".repeat(64),
            platform: "x86_64-linux".into(),
            builder_image: "builder:test".into(),
            builder_image_digest: format!("sha256:{}", "2".repeat(64)),
            sbom_sha256: "3".repeat(64),
        };
        let receipt = build_receipt(
            &binding,
            ReceiptInput {
                status: EnvironmentBuilderStatus::Succeeded,
                store_path: "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-devenv-shell-env",
                output_sha256: &"4".repeat(64),
                log_ref: "build.log",
                attestation: SandboxAttestation::default(),
                blockers: Vec::new(),
                duration_ms: 1,
                sbom_sha256: "",
            },
        );
        assert_eq!(receipt.spec_sha256, binding.spec_sha256);
        assert_eq!(receipt.builder_policy_revision, BUILDER_POLICY_REVISION);
        assert_eq!(receipt.status, EnvironmentBuilderStatus::Succeeded);
        assert_eq!(receipt.output_sha256, "4".repeat(64));
        assert_eq!(receipt.sbom_sha256, binding.sbom_sha256);
    }

    #[test]
    fn failed_receipt_carries_a_typed_blocker() {
        let binding = ReceiptBinding::from_json(&serde_json::json!({
            "specSha256": "a".repeat(64),
        }));
        let receipt = build_receipt(
            &binding,
            ReceiptInput {
                status: EnvironmentBuilderStatus::Failed,
                store_path: "",
                output_sha256: "",
                log_ref: "build.log",
                attestation: SandboxAttestation::default(),
                blockers: vec![EnvironmentBlocker {
                    code: EnvironmentBlockerCode::EnvironmentNetworkDenied,
                    message: "offline miss".into(),
                }],
                duration_ms: 1,
                sbom_sha256: "",
            },
        );
        assert_eq!(
            receipt.blockers[0].code,
            EnvironmentBlockerCode::EnvironmentNetworkDenied
        );
        assert_eq!(receipt.output_sha256, "");
    }

    #[test]
    fn mountinfo_parser_rejects_malformed_documents() {
        let good = "1 0 0:1 / / rw - overlay overlay rw\n";
        let (parsed, complete) = parse_mountinfo(good);
        assert!(complete);
        assert_eq!(parsed[0].mount_point, "/");
        let (_, complete) = parse_mountinfo("not mountinfo\n");
        assert!(!complete);
        let (_, complete) = parse_mountinfo("");
        assert!(!complete);
    }
}
