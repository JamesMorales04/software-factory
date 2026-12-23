//! Deterministic WSL2 ext4 workspace path policy and Windows-display path
//! translation.
//!
//! The policy is lexical first and then verifies the real filesystem object
//! (canonicalization resolves symlinks) for paths that must already exist. The
//! lexical translation is pure and runs identically on Linux and Windows.

use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathPolicyError {
    Empty,
    ControlCharacter,
    SurroundingWhitespace,
    WindowsDrivePath,
    WindowsDevicePath,
    UncPath,
    RelativePath,
    Backslash,
    Traversal,
    NonCanonical(String),
    RootDirectory,
    WindowsMount,
    SystemPath,
    OneDrive,
    WindowsProfile,
    HostHome,
    NotAccessible(String),
    SymlinkEscape(String),
    NotDirectory,
    OverlappingRoots,
    DuplicateRoot,
    InvalidDistribution,
    InvalidDisplayPath(String),
}

impl fmt::Display for PathPolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("path is empty"),
            Self::ControlCharacter => {
                formatter.write_str("path must not contain control characters")
            }
            Self::SurroundingWhitespace => {
                formatter.write_str("path must not have surrounding whitespace")
            }
            Self::WindowsDrivePath => formatter.write_str(
                "Windows drive paths (for example C:\\...) are not accepted; use a path inside WSL2 ext4",
            ),
            Self::WindowsDevicePath => formatter.write_str(
                "Windows verbatim/device paths (\\\\?\\... or \\\\.\\...) are not accepted",
            ),
            Self::UncPath => formatter.write_str(
                "UNC/network share paths are not accepted; only \\\\wsl.localhost\\<distro>\\... display paths can be translated",
            ),
            Self::RelativePath => formatter.write_str("path must be absolute"),
            Self::Backslash => formatter.write_str(
                "path must use POSIX '/' separators; Windows separators are not accepted for Linux paths",
            ),
            Self::Traversal => formatter.write_str("path must not contain '.' or '..' components"),
            Self::NonCanonical(reason) => write!(formatter, "path is not canonical: {reason}"),
            Self::RootDirectory => {
                formatter.write_str("the filesystem root cannot be a workspace root")
            }
            Self::WindowsMount => formatter.write_str(
                "paths under /mnt or Docker Desktop host mounts are Windows/host mounts, not WSL2 ext4",
            ),
            Self::SystemPath => formatter.write_str(
                "system or pseudo-filesystem paths are not valid WSL2 ext4 workspace roots",
            ),
            Self::OneDrive => formatter.write_str(
                "OneDrive or synchronized Windows folders are not valid workspace roots",
            ),
            Self::WindowsProfile => formatter.write_str(
                "Windows user profile directories are not valid workspace roots",
            ),
            Self::HostHome => formatter.write_str(
                "the host/distribution HOME directory cannot be a workspace root",
            ),
            Self::NotAccessible(reason) => write!(formatter, "path is not accessible: {reason}"),
            Self::SymlinkEscape(reason) => {
                write!(formatter, "path resolves through an unsafe symlink: {reason}")
            }
            Self::NotDirectory => formatter.write_str("workspace root is not a directory"),
            Self::OverlappingRoots => {
                formatter.write_str("workspace roots must not overlap (one contains another)")
            }
            Self::DuplicateRoot => formatter.write_str("duplicate workspace roots are not allowed"),
            Self::InvalidDistribution => formatter.write_str(
                "WSL distribution name must be non-empty and contain only ASCII letters, digits, '.', '_' or '-'",
            ),
            Self::InvalidDisplayPath(reason) => {
                write!(formatter, "invalid Windows WSL display path: {reason}")
            }
        }
    }
}

impl std::error::Error for PathPolicyError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslatedPath {
    pub distribution: String,
    pub linux_path: String,
}

const WSL_DISPLAY_HOSTS: [&str; 2] = ["wsl.localhost", "wsl$"];

const SYSTEM_TOP_LEVEL: &[&str] = &[
    "proc", "sys", "dev", "boot", "etc", "usr", "bin", "sbin", "lib", "lib32", "lib64", "libx32",
    "run", "media", "snap", "host_mnt",
];

/// Validates a WSL distribution name used in command arguments and display
/// paths.
pub fn validate_distro_name(name: &str) -> Result<(), PathPolicyError> {
    if name.is_empty() || name.len() > 64 {
        return Err(PathPolicyError::InvalidDistribution);
    }
    if name.starts_with('-') {
        return Err(PathPolicyError::InvalidDistribution);
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        || matches!(name, "." | "..")
    {
        return Err(PathPolicyError::InvalidDistribution);
    }
    Ok(())
}

fn is_drive_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_device_or_verbatim(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("\\\\?\\")
        || lower.starts_with("//?/")
        || lower.starts_with("\\\\.\\")
        || lower.starts_with("//./")
}

fn has_onedrive_component(components: &[String]) -> bool {
    components.iter().any(|component| {
        let lower = component.to_ascii_lowercase();
        lower == "onedrive"
            || lower.starts_with("onedrive - ")
            || lower.starts_with("onedrive-")
            || lower == "onedrivetemp"
    })
}

fn has_windows_profile_component(components: &[String]) -> bool {
    components
        .iter()
        .any(|component| component.eq_ignore_ascii_case("AppData"))
}

/// Normalizes an absolute POSIX path and rejects Windows forms, traversal and
/// non-canonical separators. Returns `/` for the root.
pub fn normalize_absolute_posix(path: &str) -> Result<String, PathPolicyError> {
    if path.is_empty() {
        return Err(PathPolicyError::Empty);
    }
    if path.chars().any(char::is_control) {
        return Err(PathPolicyError::ControlCharacter);
    }
    if is_drive_path(path) {
        return Err(PathPolicyError::WindowsDrivePath);
    }
    if is_device_or_verbatim(path) {
        return Err(PathPolicyError::WindowsDevicePath);
    }
    if path.starts_with("\\\\") || path.starts_with("//") {
        return Err(PathPolicyError::UncPath);
    }
    if path.contains('\\') {
        return Err(PathPolicyError::Backslash);
    }
    if !path.starts_with('/') {
        return Err(PathPolicyError::RelativePath);
    }
    let trimmed = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if trimmed.is_empty() {
        return Ok("/".to_owned());
    }
    let mut components = Vec::new();
    for component in trimmed.split('/').skip(1) {
        if component.is_empty() {
            return Err(PathPolicyError::NonCanonical(
                "empty path component (duplicate '/')".to_owned(),
            ));
        }
        if matches!(component, "." | "..") {
            return Err(PathPolicyError::Traversal);
        }
        components.push(component);
    }
    if components.is_empty() {
        Ok("/".to_owned())
    } else {
        Ok(format!("/{}", components.join("/")))
    }
}

/// Validates a Linux/WSL2 ext4 workspace path lexically and returns its
/// normalized form.
pub fn validate_linux_workspace_path(path: &str) -> Result<String, PathPolicyError> {
    let normalized = normalize_absolute_posix(path)?;
    if normalized == "/" {
        return Err(PathPolicyError::RootDirectory);
    }
    let components: Vec<String> = normalized.split('/').skip(1).map(str::to_owned).collect();
    let first = components[0].to_ascii_lowercase();
    if first == "mnt" || first == "host_mnt" {
        return Err(PathPolicyError::WindowsMount);
    }
    if first == "run"
        && components.get(1).is_some_and(|second| {
            second.eq_ignore_ascii_case("desktop") || second.eq_ignore_ascii_case("host")
        })
    {
        return Err(PathPolicyError::WindowsMount);
    }
    if SYSTEM_TOP_LEVEL.contains(&first.as_str()) {
        return Err(PathPolicyError::SystemPath);
    }
    if has_onedrive_component(&components) {
        return Err(PathPolicyError::OneDrive);
    }
    if has_windows_profile_component(&components) {
        return Err(PathPolicyError::WindowsProfile);
    }
    Ok(normalized)
}

/// Validates an executable path inside the WSL2 distribution (for example
/// `/usr/local/bin/factory`). System directories are allowed here, but Windows
/// mounts, traversals and Windows path forms are not.
pub fn validate_linux_executable_path(path: &str) -> Result<String, PathPolicyError> {
    let normalized = normalize_absolute_posix(path)?;
    if normalized == "/" {
        return Err(PathPolicyError::RootDirectory);
    }
    let components: Vec<String> = normalized.split('/').skip(1).map(str::to_owned).collect();
    let first = components[0].to_ascii_lowercase();
    if first == "mnt" || first == "host_mnt" {
        return Err(PathPolicyError::WindowsMount);
    }
    if first == "run"
        && components.get(1).is_some_and(|second| {
            second.eq_ignore_ascii_case("desktop") || second.eq_ignore_ascii_case("host")
        })
    {
        return Err(PathPolicyError::WindowsMount);
    }
    if has_onedrive_component(&components) {
        return Err(PathPolicyError::OneDrive);
    }
    Ok(normalized)
}

fn normalized_home(home: Option<&str>) -> Option<String> {
    home.and_then(|home| normalize_absolute_posix(home).ok())
}

/// Validates a workspace root as a canonical WSL2 ext4 path and rejects host
/// HOME itself and distribution home roots.
pub fn validate_workspace_root(path: &str, home: Option<&str>) -> Result<String, PathPolicyError> {
    let normalized = validate_linux_workspace_path(path)?;
    let lowered = normalized.to_ascii_lowercase();
    if matches!(lowered.as_str(), "/home" | "/root" | "/users") {
        return Err(PathPolicyError::HostHome);
    }
    if let Some(home) = normalized_home(home)
        && normalized == home
    {
        return Err(PathPolicyError::HostHome);
    }
    Ok(normalized)
}

/// Translates a Windows display path (`\\wsl.localhost\<distro>\...` or
/// `\\wsl$\<distro>\...`) to its WSL2 Linux path and validates the translated
/// path with the workspace path policy.
pub fn translate_windows_display_path(input: &str) -> Result<TranslatedPath, PathPolicyError> {
    if input.is_empty() {
        return Err(PathPolicyError::Empty);
    }
    if input.chars().any(char::is_control) {
        return Err(PathPolicyError::ControlCharacter);
    }
    if input.trim() != input {
        return Err(PathPolicyError::SurroundingWhitespace);
    }
    if is_drive_path(input) {
        return Err(PathPolicyError::WindowsDrivePath);
    }
    if is_device_or_verbatim(input) {
        return Err(PathPolicyError::WindowsDevicePath);
    }
    if !(input.starts_with("\\\\") || input.starts_with("//")) {
        return Err(PathPolicyError::InvalidDisplayPath(
            "expected \\\\wsl.localhost\\<distro>\\... or \\\\wsl$\\<distro>\\...".to_owned(),
        ));
    }
    let remainder = &input[2..];
    let components: Vec<&str> = remainder.split(['\\', '/']).collect();
    if components.is_empty() || components.iter().any(|component| component.is_empty()) {
        return Err(PathPolicyError::InvalidDisplayPath(
            "path contains an empty component".to_owned(),
        ));
    }
    let host = components[0];
    if !WSL_DISPLAY_HOSTS
        .iter()
        .any(|candidate| host.eq_ignore_ascii_case(candidate))
    {
        return Err(PathPolicyError::UncPath);
    }
    let distribution = components.get(1).copied().unwrap_or_default();
    validate_distro_name(distribution)?;
    let rest = &components[2..];
    if rest.is_empty() {
        return Err(PathPolicyError::InvalidDisplayPath(
            "display path does not name a directory inside the distribution".to_owned(),
        ));
    }
    for component in rest {
        if matches!(*component, "." | "..") {
            return Err(PathPolicyError::Traversal);
        }
        if component.contains(':') {
            return Err(PathPolicyError::InvalidDisplayPath(
                "path component contains ':'".to_owned(),
            ));
        }
    }
    let linux_path = format!("/{}", rest.join("/"));
    let linux_path = validate_linux_workspace_path(&linux_path)?;
    Ok(TranslatedPath {
        distribution: distribution.to_owned(),
        linux_path,
    })
}

/// Builds the Windows display path for a validated Linux path. This is for
/// display only; execution always uses the Linux path.
pub fn to_windows_display_path(
    distribution: &str,
    linux_path: &str,
) -> Result<String, PathPolicyError> {
    validate_distro_name(distribution)?;
    let normalized = validate_linux_workspace_path(linux_path)?;
    Ok(format!(
        "\\\\wsl.localhost\\{distribution}{}",
        normalized.replace('/', "\\")
    ))
}

/// Validates an existing workspace root, resolves symlinks with
/// `canonicalize`, re-applies the lexical policy to the resolved path and,
/// when `approved_root` is provided, rejects paths escaping that root.
pub fn validate_existing_workspace_root(
    path: &str,
    home: Option<&str>,
    approved_root: Option<&Path>,
) -> Result<PathBuf, PathPolicyError> {
    let lexical = validate_workspace_root(path, home)?;
    let lexical_path = PathBuf::from(&lexical);
    fs::symlink_metadata(&lexical_path).map_err(|error| {
        PathPolicyError::NotAccessible(format!(
            "cannot inspect {}: {error}",
            lexical_path.display()
        ))
    })?;
    let canonical = fs::canonicalize(&lexical_path).map_err(|error| {
        PathPolicyError::NotAccessible(format!(
            "cannot resolve {}: {error}",
            lexical_path.display()
        ))
    })?;
    let canonical_text = canonical.to_str().ok_or_else(|| {
        PathPolicyError::NotAccessible(format!(
            "resolved path {} is not valid UTF-8",
            canonical.display()
        ))
    })?;
    validate_workspace_root(canonical_text, home)?;
    if !canonical.is_dir() {
        return Err(PathPolicyError::NotDirectory);
    }
    if let Some(approved_root) = approved_root {
        let approved_canonical = fs::canonicalize(approved_root).map_err(|error| {
            PathPolicyError::NotAccessible(format!(
                "cannot resolve approved root {}: {error}",
                approved_root.display()
            ))
        })?;
        if !canonical.starts_with(&approved_canonical) {
            return Err(PathPolicyError::SymlinkEscape(format!(
                "{} resolves outside approved root {}",
                lexical_path.display(),
                approved_canonical.display()
            )));
        }
    }
    if canonical != lexical_path {
        // Make sure a symlink did not redirect to a disallowed location; the
        // canonical validation above already checked that, so returning the
        // canonical path is safe.
        return Ok(canonical);
    }
    Ok(canonical)
}

/// Validates a workspace path that may not exist yet (for example Factory's
/// per-Attempt state directories). The nearest existing ancestor is
/// canonicalized and checked against the policy.
pub fn validate_potential_workspace_path(
    path: &str,
    home: Option<&str>,
    approved_root: Option<&Path>,
) -> Result<PathBuf, PathPolicyError> {
    let lexical = validate_workspace_root(path, home)?;
    let lexical_path = PathBuf::from(&lexical);
    if lexical_path.exists() {
        return validate_existing_workspace_root(&lexical, home, approved_root);
    }
    let approved_canonical = approved_root
        .map(|root| {
            fs::canonicalize(root).map_err(|error| {
                PathPolicyError::NotAccessible(format!(
                    "cannot resolve approved root {}: {error}",
                    root.display()
                ))
            })
        })
        .transpose()?;
    let mut current = PathBuf::from("/");
    for component in lexical_path.components().skip(1) {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    let resolved = fs::canonicalize(&current).map_err(|error| {
                        PathPolicyError::SymlinkEscape(format!(
                            "symlink {} cannot be resolved safely: {error}",
                            current.display()
                        ))
                    })?;
                    let resolved_text = resolved.to_str().ok_or_else(|| {
                        PathPolicyError::NotAccessible(format!(
                            "resolved symlink {} is not valid UTF-8",
                            resolved.display()
                        ))
                    })?;
                    validate_linux_workspace_path(resolved_text)?;
                    if let Some(approved) = &approved_canonical
                        && !resolved.starts_with(approved)
                    {
                        return Err(PathPolicyError::SymlinkEscape(format!(
                            "{} resolves outside approved root {}",
                            current.display(),
                            approved.display()
                        )));
                    }
                    current = resolved;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(PathPolicyError::NotAccessible(format!(
                    "cannot inspect {}: {error}",
                    current.display()
                )));
            }
        }
    }
    let current_text = current.to_str().ok_or_else(|| {
        PathPolicyError::NotAccessible(format!(
            "resolved ancestor {} is not valid UTF-8",
            current.display()
        ))
    })?;
    validate_linux_workspace_path(current_text)?;
    if let Some(approved) = &approved_canonical
        && !current.starts_with(approved)
    {
        return Err(PathPolicyError::SymlinkEscape(format!(
            "{} resolves outside approved root {}",
            lexical_path.display(),
            approved.display()
        )));
    }
    Ok(lexical_path)
}

/// Rejects duplicate or overlapping workspace roots (equal, ancestor or
/// descendant) so mutable workspaces cannot be reused or nested.
pub fn validate_disjoint_roots(roots: &[PathBuf]) -> Result<(), PathPolicyError> {
    for (index, first) in roots.iter().enumerate() {
        for second in roots.iter().skip(index + 1) {
            if first == second {
                return Err(PathPolicyError::DuplicateRoot);
            }
            if first.starts_with(second) || second.starts_with(first) {
                return Err(PathPolicyError::OverlappingRoots);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::{
        PathPolicyError, to_windows_display_path, translate_windows_display_path,
        validate_disjoint_roots, validate_distro_name, validate_existing_workspace_root,
        validate_linux_workspace_path, validate_potential_workspace_path, validate_workspace_root,
    };

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "factory-path-policy-{name}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn allows_canonical_paths_inside_wsl2_ext4() {
        for path in [
            "/home/operator/src/software-factory",
            "/workspaces/software-factory",
            "/tmp/factory-test/workspace",
            "/srv/factory/project",
        ] {
            assert_eq!(validate_linux_workspace_path(path), Ok(path.to_owned()));
        }
        assert_eq!(
            validate_linux_workspace_path("/home/operator/src/project/"),
            Ok("/home/operator/src/project".to_owned())
        );
    }

    #[test]
    fn rejects_windows_drive_verbatim_unc_and_mnt_paths() {
        for path in [
            "C:\\Users\\operator\\project",
            "c:/Users/operator/project",
            "\\\\?\\C:\\Users\\operator\\project",
            "//?/C:/project",
            "\\\\.\\pipe\\factory",
            "\\\\server\\share\\project",
            "//server/share/project",
            "/mnt/c/Users/operator/project",
            "/mnt/C/project",
            "/mnt/d/",
            "/mnt/wsl/containers",
            "/run/desktop/mnt/host/c/project",
            "/host_mnt/c/project",
        ] {
            let error =
                validate_linux_workspace_path(path).expect_err(&format!("must reject {path:?}"));
            assert!(
                matches!(
                    error,
                    PathPolicyError::WindowsDrivePath
                        | PathPolicyError::WindowsDevicePath
                        | PathPolicyError::UncPath
                        | PathPolicyError::WindowsMount
                ),
                "{path}: {error:?}"
            );
        }
    }

    #[test]
    fn rejects_system_traversal_onedrive_profile_and_noncanonical_paths() {
        for path in [
            "/",
            "/proc/self/root",
            "/sys/kernel",
            "/dev/shm/x",
            "/run/user/1000/x",
            "/etc/factory",
            "/usr/local/src",
            "/media/usb/project",
            "/home/operator/OneDrive/project",
            "/home/operator/OneDrive - Contoso/project",
            "/mnt/c/Users/operator/AppData/Waiver",
            "/home/operator/AppData/project",
        ] {
            assert!(
                validate_linux_workspace_path(path).is_err(),
                "must reject {path:?}"
            );
        }
        for path in [
            "home/operator/src",
            "/home/../etc",
            "/home/operator/./project",
            "/home//operator/project",
            "/home/operator/proj\\ect",
            "/home/operator/bad\npath",
            "",
        ] {
            assert!(
                validate_linux_workspace_path(path).is_err(),
                "must reject {path:?}"
            );
        }
    }

    #[test]
    fn rejects_host_home_and_distribution_home_roots() {
        assert_eq!(
            validate_workspace_root("/home/operator", Some("/home/operator")),
            Err(PathPolicyError::HostHome)
        );
        assert!(validate_workspace_root("/home/operator", None).is_ok());
        assert_eq!(
            validate_workspace_root("/home", Some("/home/operator")),
            Err(PathPolicyError::HostHome)
        );
        assert_eq!(
            validate_workspace_root("/root", Some("/root")),
            Err(PathPolicyError::HostHome)
        );
        assert_eq!(
            validate_workspace_root("/home/operator/src/app", Some("/home/operator")),
            Ok("/home/operator/src/app".to_owned())
        );
    }

    #[test]
    fn translates_wsl_display_paths_and_round_trips() {
        let translated = translate_windows_display_path(
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\src\\software-factory",
        )
        .expect("wsl.localhost path");
        assert_eq!(translated.distribution, "Ubuntu");
        assert_eq!(translated.linux_path, "/home/operator/src/software-factory");

        let legacy =
            translate_windows_display_path("\\\\wsl$\\Ubuntu-22.04\\workspaces\\software-factory")
                .expect("wsl$ path");
        assert_eq!(legacy.distribution, "Ubuntu-22.04");
        assert_eq!(legacy.linux_path, "/workspaces/software-factory");

        let slash = translate_windows_display_path("//wsl.localhost/Ubuntu/home/operator/src")
            .expect("dedicated slash form");
        assert_eq!(slash.linux_path, "/home/operator/src");

        assert_eq!(
            to_windows_display_path("Ubuntu", "/home/operator/src/software-factory"),
            Ok("\\\\wsl.localhost\\Ubuntu\\home\\operator\\src\\software-factory".to_owned())
        );
    }

    #[test]
    fn rejects_windows_host_and_unsafe_display_paths() {
        for path in [
            "C:\\Users\\operator\\src\\software-factory",
            "\\\\?\\C:\\Users\\operator\\src",
            "\\\\?\\wsl.localhost\\Ubuntu\\home\\operator\\src",
            "\\\\server\\share\\src",
            "//fileserver/team/src",
            "\\\\wsl.localhost\\Ubuntu\\mnt\\c\\Users\\operator\\src",
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\OneDrive\\src",
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\..\\operator\\src",
            "\\\\wsl.localhost\\Ubuntu",
            "\\\\wsl.localhost\\Ubuntu\\",
            "\\\\wsl.localhost\\..\\..\\etc",
            "relative\\path",
            "\\\\wsl.localhost\\Ubuntu\\home\\operator\\Name:Stream",
        ] {
            assert!(
                translate_windows_display_path(path).is_err(),
                "must reject {path:?}"
            );
        }
    }

    #[test]
    fn validates_distribution_names() {
        for name in ["Ubuntu", "Ubuntu-22.04", "Debian_12", "wsl2.dist"] {
            assert!(validate_distro_name(name).is_ok(), "{name}");
        }
        for name in ["", "-Ubuntu", "Ubuntu 22.04", "Ubuntu/evil", "..", "a\\b"] {
            assert!(validate_distro_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn validates_existing_roots_and_resolves_symlinks_safely() {
        let temp = TempDir::new("existing");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("project dir");
        let root_text = root.to_str().expect("utf8");
        let canonical =
            validate_existing_workspace_root(root_text, None, None).expect("existing directory");
        assert_eq!(canonical, fs::canonicalize(&root).expect("canonical"));

        let file = temp.path().join("file");
        fs::write(&file, "not a directory").expect("file");
        assert_eq!(
            validate_existing_workspace_root(file.to_str().expect("utf8"), None, None),
            Err(PathPolicyError::NotDirectory)
        );
        assert!(matches!(
            validate_existing_workspace_root(
                temp.path().join("missing").to_str().expect("utf8"),
                None,
                None
            ),
            Err(PathPolicyError::NotAccessible(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_that_escape_the_approved_root_or_ext4_policy() {
        let temp = TempDir::new("symlink");
        let approved = temp.path().join("approved");
        let outside = temp.path().join("outside");
        fs::create_dir(&approved).expect("approved");
        fs::create_dir(&outside).expect("outside");
        let escaping = approved.join("escape");
        std::os::unix::fs::symlink(&outside, &escaping).expect("symlink outside");
        let error = validate_existing_workspace_root(
            escaping.to_str().expect("utf8"),
            None,
            Some(&approved),
        )
        .expect_err("escaping symlink");
        assert!(
            matches!(error, PathPolicyError::SymlinkEscape(_)),
            "{error:?}"
        );

        let to_system = approved.join("to-proc");
        std::os::unix::fs::symlink(Path::new("/proc"), &to_system).expect("symlink proc");
        let error = validate_existing_workspace_root(to_system.to_str().expect("utf8"), None, None)
            .expect_err("system symlink");
        assert!(matches!(error, PathPolicyError::SystemPath), "{error:?}");

        let inside = approved.join("project");
        fs::create_dir(&inside).expect("inside");
        let internal_link = approved.join("internal");
        std::os::unix::fs::symlink(&inside, &internal_link).expect("symlink inside");
        let resolved = validate_existing_workspace_root(
            internal_link.to_str().expect("utf8"),
            None,
            Some(&approved),
        )
        .expect("internal symlink");
        assert_eq!(resolved, fs::canonicalize(&inside).expect("canonical"));
    }

    #[test]
    fn validates_nonexistent_potential_paths_through_existing_ancestors() {
        let temp = TempDir::new("potential");
        let future = temp
            .path()
            .join("state")
            .join("workspaces")
            .join("attempt-1");
        let lexical = future.to_str().expect("utf8");
        assert_eq!(
            validate_potential_workspace_path(lexical, None, None),
            Ok(PathBuf::from(lexical))
        );
        assert!(validate_potential_workspace_path("/mnt/c/work", None, None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_escaping_and_dangling_potential_symlinks() {
        let temp = TempDir::new("potential-symlink");
        let escape_root = temp.path().join("approved");
        fs::create_dir(&escape_root).expect("approved");
        let link = escape_root.join("link");
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, &link).expect("symlink");
        let escaped = link.join("nested").join("workspace");
        let error = validate_potential_workspace_path(
            escaped.to_str().expect("utf8"),
            None,
            Some(&escape_root),
        )
        .expect_err("escaping ancestor");
        assert!(
            matches!(error, PathPolicyError::SymlinkEscape(_)),
            "{error:?}"
        );

        let dangling_target = temp.path().join("does-not-exist");
        let dangling_link = escape_root.join("dangling-link");
        std::os::unix::fs::symlink(&dangling_target, &dangling_link).expect("dangling symlink");
        let through_dangling = dangling_link.join("child");
        let error =
            validate_potential_workspace_path(through_dangling.to_str().expect("utf8"), None, None)
                .expect_err("dangling symlink must fail closed");
        assert!(
            matches!(error, PathPolicyError::SymlinkEscape(_)),
            "{error:?}"
        );
    }

    #[test]
    fn rejects_duplicate_and_overlapping_roots() {
        let roots = vec![
            PathBuf::from("/home/operator/src/a"),
            PathBuf::from("/home/operator/src/b"),
        ];
        assert!(validate_disjoint_roots(&roots).is_ok());
        assert_eq!(
            validate_disjoint_roots(&[
                PathBuf::from("/home/operator/src/a"),
                PathBuf::from("/home/operator/src/a"),
            ]),
            Err(PathPolicyError::DuplicateRoot)
        );
        assert_eq!(
            validate_disjoint_roots(&[
                PathBuf::from("/home/operator/src/a"),
                PathBuf::from("/home/operator/src/a/nested"),
            ]),
            Err(PathPolicyError::OverlappingRoots)
        );
        assert_eq!(
            validate_disjoint_roots(&[
                PathBuf::from("/home/operator/src/a/nested"),
                PathBuf::from("/home/operator/src/a"),
            ]),
            Err(PathPolicyError::OverlappingRoots)
        );
        assert!(
            validate_disjoint_roots(&[
                PathBuf::from("/home/operator/src/a"),
                PathBuf::from("/home/operator/src/ab"),
            ])
            .is_ok()
        );
    }
}
