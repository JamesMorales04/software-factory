//! Per-project path policy.
//!
//! Path policy is default allow-all. Excluded paths narrow what a project
//! permits; they can never widen the hard exclusions below. Hard exclusions
//! cover version-control internals, environment files, credential stores and
//! private-key formats regardless of project configuration.

use std::fmt;

/// Path components that are always excluded, regardless of project settings.
pub const HARD_EXCLUDED_COMPONENTS: &[&str] = &[
    ".git",
    ".ssh",
    ".aws",
    ".kube",
    ".docker",
    ".gnupg",
    "secret",
    "secrets",
    "credential",
    "credentials",
    "password",
    "passwords",
];

/// File suffixes that are always excluded (private keys, certificate bundles
/// and environment files).
const HARD_EXCLUDED_SUFFIXES: &[&str] = &[".pem", ".key", ".p12", ".pfx"];

const MAX_PATH_LEN: usize = 1_000;
const MAX_PATTERN_LEN: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectPolicyError {
    InvalidPath(String),
    InvalidExcludedPath(String),
}

impl fmt::Display for ProjectPolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(path) => write!(formatter, "invalid repository path: {path}"),
            Self::InvalidExcludedPath(pattern) => {
                write!(formatter, "invalid excluded path pattern: {pattern}")
            }
        }
    }
}

impl std::error::Error for ProjectPolicyError {}

/// Whether a relative repository path touches a hard-excluded component or
/// secret-bearing suffix. Case-insensitive for portability.
pub fn is_hard_excluded_path(path: &str) -> bool {
    let normalized = path.trim_start_matches("./");
    for component in normalized.split('/') {
        if component.is_empty() {
            continue;
        }
        let lower = component.to_ascii_lowercase();
        if HARD_EXCLUDED_COMPONENTS
            .iter()
            .any(|excluded| lower == *excluded)
        {
            return true;
        }
        if lower.starts_with(".env") {
            return true;
        }
        if lower.contains("secret") || lower.contains("credential") || lower.contains("password") {
            return true;
        }
        if HARD_EXCLUDED_SUFFIXES
            .iter()
            .any(|suffix| lower.ends_with(suffix))
        {
            return true;
        }
    }
    false
}

/// Validate a list of project excluded-path patterns. Patterns are relative
/// directories, exact files, or simple `*` globs. Absolute paths, traversal
/// segments, backslashes, control characters and empty components are refused.
pub fn validate_excluded_paths(excluded_paths: &[String]) -> Result<(), ProjectPolicyError> {
    for pattern in excluded_paths {
        validate_pattern(pattern)?;
    }
    Ok(())
}

fn validate_pattern(pattern: &str) -> Result<(), ProjectPolicyError> {
    let invalid = || ProjectPolicyError::InvalidExcludedPath(pattern.to_owned());
    if pattern.is_empty()
        || pattern.len() > MAX_PATTERN_LEN
        || pattern.trim() != pattern
        || pattern.starts_with('/')
        || pattern.ends_with('/')
        || pattern.contains('\\')
        || pattern.chars().any(char::is_control)
        || pattern == "."
    {
        return Err(invalid());
    }
    for component in pattern.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(invalid());
        }
        if component.chars().any(|character| character == '\0') {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Whether `path` is matched by any configured exclusion. An empty list is
/// allow-all. Exact paths and directory prefixes reuse
/// [`crate::workspace::path_covered`]; patterns containing `*` use a portable
/// glob matcher where `*` matches any sequence of characters.
pub fn is_path_excluded(path: &str, excluded_paths: &[String]) -> bool {
    let normalized = path.trim_start_matches("./");
    excluded_paths.iter().any(|pattern| {
        let pattern = pattern.trim_end_matches('/');
        if pattern.contains('*') {
            glob_matches(pattern, normalized)
        } else {
            crate::workspace::path_covered(normalized, std::slice::from_ref(&pattern.to_owned()))
        }
    })
}

fn glob_matches(pattern: &str, value: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut pattern_index, mut value_index) = (0usize, 0usize);
    let mut star_index: Option<usize> = None;
    let mut star_value_index = 0usize;
    while value_index < value.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == value[value_index] || pattern[pattern_index] == '?')
        {
            pattern_index += 1;
            value_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star_index = Some(pattern_index);
            pattern_index += 1;
            star_value_index = value_index;
        } else if let Some(star) = star_index {
            pattern_index = star + 1;
            star_value_index += 1;
            value_index = star_value_index;
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

/// Whether a write to `path` is allowed by the hard exclusions and the
/// project's excluded paths. The path must be a safe relative repository path.
pub fn path_write_allowed(path: &str, excluded_paths: &[String]) -> bool {
    if path.is_empty()
        || path.len() > MAX_PATH_LEN
        || !crate::workspace::is_safe_repository_path(path)
    {
        return false;
    }
    if validate_excluded_paths(excluded_paths).is_err() {
        return false;
    }
    if is_hard_excluded_path(path) {
        return false;
    }
    !is_path_excluded(path, excluded_paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patterns(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn default_policy_is_allow_all() {
        let excluded = Vec::new();
        assert!(path_write_allowed("src/main.rs", &excluded));
        assert!(path_write_allowed("docs/README.md", &excluded));
        assert!(path_write_allowed("assets/image.png", &excluded));
        assert!(validate_excluded_paths(&excluded).is_ok());
        assert!(!is_path_excluded("src/main.rs", &excluded));
    }

    #[test]
    fn configured_exclusions_block_exact_files_and_directory_prefixes() {
        let excluded = patterns(&["generated", "docs/private.md", "*.snap"]);
        assert!(validate_excluded_paths(&excluded).is_ok());
        assert!(is_path_excluded("generated/code.rs", &excluded));
        assert!(is_path_excluded("generated", &excluded));
        assert!(is_path_excluded("docs/private.md", &excluded));
        assert!(is_path_excluded("ui/tests/main.snap", &excluded));
        assert!(!path_write_allowed("generated/code.rs", &excluded));
        assert!(!path_write_allowed("docs/private.md", &excluded));
        assert!(!path_write_allowed("ui/tests/main.snap", &excluded));
        assert!(path_write_allowed("src/main.rs", &excluded));
        // Prefix matching must remain component-aware.
        assert!(path_write_allowed("generated_extra/code.rs", &excluded));
    }

    #[test]
    fn traversal_and_unsafe_paths_are_refused() {
        let excluded = Vec::new();
        for path in [
            "../outside.txt",
            "src/../../outside",
            "/etc/passwd",
            "src//main.rs",
            "src/main.rs/",
            "src\\main.rs",
            "./src/main.rs",
            "src/./main.rs",
            "",
        ] {
            assert!(!path_write_allowed(path, &excluded), "path {path}");
        }
        for bad in [
            "../outside",
            "src/../secret",
            "/absolute",
            "trailing/",
            "back\\slash",
            "",
            ".",
            "src//main",
        ] {
            assert!(
                validate_excluded_paths(&patterns(&[bad])).is_err(),
                "pattern {bad}"
            );
        }
    }

    #[test]
    fn hard_exclusions_block_secrets_and_vcs_internals() {
        let excluded = Vec::new();
        for path in [
            ".git/config",
            ".env",
            ".env.local",
            "config/.env.production",
            ".ssh/id_rsa",
            ".aws/credentials",
            ".kube/config",
            ".docker/config.json",
            ".gnupg/pubring.kbx",
            "secrets/token.txt",
            "config/credentials.json",
            "config/password.txt",
            "certs/server.pem",
            "certs/server.KEY",
            "keys/archive.p12",
            "keys/bundle.pfx",
        ] {
            assert!(is_hard_excluded_path(path), "path {path}");
            assert!(!path_write_allowed(path, &excluded), "path {path}");
        }
        assert!(path_write_allowed("src/lib.rs", &excluded));
        assert!(path_write_allowed("docs/keys-guide.md", &excluded));
    }
}
