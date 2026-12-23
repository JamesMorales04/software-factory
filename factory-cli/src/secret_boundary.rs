//! Secret-boundary helpers shared by CLI argument parsing, doctor and launcher.
//!
//! These functions never return or print secret values. They only classify
//! argument/variable names so diagnostics can report a redacted label.

/// A Factory environment variable that would place a credential in the host
/// process environment instead of a private `0600` env file.
pub fn is_factory_secret_env_name(name: &str) -> bool {
    name.to_ascii_uppercase().starts_with("FACTORY_") && is_secret_env_name(name)
}

/// A process environment variable name that looks like a credential. Doctor
/// rejects these so secrets are not carried in the host environment.
pub fn is_secret_env_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if upper.is_empty() {
        return false;
    }
    upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("CREDENTIAL")
        || upper.contains("API_KEY")
        || upper.contains("PRIVATE_KEY")
        || upper.ends_with("_KEY")
        || upper.contains("_KEY_")
}

/// Broader secret-name predicate for values passed as command-line arguments.
pub fn is_any_secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let normalized = upper.trim_start_matches('-').replace('-', "_");
    if normalized.is_empty() {
        return false;
    }
    normalized.contains("TOKEN")
        || normalized.contains("SECRET")
        || normalized.contains("PASSWORD")
        || normalized.contains("CREDENTIAL")
        || normalized.contains("API_KEY")
        || normalized.ends_with("_KEY")
        || normalized.contains("_KEY_")
}

/// Returns the redacted name of a secret-bearing command-line argument, if any.
///
/// Matches option forms (`--token`, `--token=value`, `--api-key value` where
/// only the flag is inspected) and `NAME=value` environment assignments. The
/// value is never included in the result.
pub fn secret_argument_name(argument: &str) -> Option<String> {
    if let Some((name, _value)) = argument.split_once('=')
        && !name.is_empty()
    {
        if name.starts_with('-') {
            return is_any_secret_name(name).then(|| name.to_owned());
        }
        let env_like = name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
        if env_like && is_any_secret_name(name) {
            return Some(name.to_owned());
        }
        return None;
    }
    if argument.starts_with('-') && is_any_secret_name(argument) {
        return Some(argument.to_owned());
    }
    None
}

/// Replaces a secret-bearing argument value with `<redacted>` for error
/// messages; non-secret arguments are returned unchanged.
pub fn redact_secret_argument(argument: &str) -> String {
    match secret_argument_name(argument) {
        Some(name) if argument.starts_with('-') => format!("{name}=<redacted>"),
        Some(name) => format!("{name}=<redacted>"),
        None => argument.to_owned(),
    }
}

/// Returns a sorted list of process environment variable names that look like
/// credentials in the process environment.
pub fn secret_env_keys_present<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut keys: Vec<String> = names
        .into_iter()
        .filter(|name| is_secret_env_name(name))
        .map(str::to_owned)
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

#[cfg(test)]
mod tests {
    use super::{
        is_factory_secret_env_name, redact_secret_argument, secret_argument_name,
        secret_env_keys_present,
    };

    #[test]
    fn classifies_factory_secret_environment_variables() {
        for name in [
            "FACTORY_MODEL_TOKEN",
            "FACTORY_PROVIDER_UPSTREAM_TOKEN",
            "FACTORY_PROVIDER_EGRESS_TOKEN",
            "FACTORY_PROVIDER_PASSWORD",
            "FACTORY_ATTEMPT_GRANT_KEY",
            "FACTORY_SUPERVISOR_CAPABILITY_KEY",
        ] {
            assert!(is_factory_secret_env_name(name), "{name}");
        }
        for name in [
            "FACTORY_MODEL_PROVIDER",
            "FACTORY_ENV_FILE",
            "FACTORY_PROVIDER_ENV_FILE",
            "FACTORY_CORE_URL",
            "GITHUB_TOKEN",
            "PATH",
        ] {
            assert!(!is_factory_secret_env_name(name), "{name}");
        }
    }

    #[test]
    fn finds_and_redacts_secret_arguments_without_leaking_values() {
        assert_eq!(
            secret_argument_name("--token=super-secret"),
            Some("--token".to_owned())
        );
        assert_eq!(
            secret_argument_name("--api-key"),
            Some("--api-key".to_owned())
        );
        assert_eq!(
            secret_argument_name("FACTORY_MODEL_TOKEN=super-secret"),
            Some("FACTORY_MODEL_TOKEN".to_owned())
        );
        assert_eq!(secret_argument_name("--json"), None);
        assert_eq!(secret_argument_name("doctor"), None);
        assert_eq!(secret_argument_name("FACTORY_PATH=/home/u"), None);

        let redacted = redact_secret_argument("--token=super-secret");
        assert_eq!(redacted, "--token=<redacted>");
        assert!(!redacted.contains("super-secret"));
        assert_eq!(redact_secret_argument("--json"), "--json");
    }

    #[test]
    fn lists_only_present_secret_environment_names() {
        let keys = secret_env_keys_present([
            "PATH",
            "FACTORY_MODEL_TOKEN",
            "FACTORY_PROVIDER_PASSWORD",
            "FACTORY_ENV_FILE",
            "GITHUB_TOKEN",
            "SSH_AUTH_SOCK",
        ]);
        assert_eq!(
            keys,
            vec![
                "FACTORY_MODEL_TOKEN".to_owned(),
                "FACTORY_PROVIDER_PASSWORD".to_owned(),
                "GITHUB_TOKEN".to_owned()
            ]
        );
        assert!(!is_factory_secret_env_name("GITHUB_TOKEN"));
    }
}
