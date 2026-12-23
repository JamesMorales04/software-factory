use factory_cli::command::CommandRunner;

pub(crate) fn version(runner: &dyn CommandRunner) -> Result<String, String> {
    let output = runner
        .capture("podman", &["--version".to_owned()])
        .map_err(|error| format!("podman executable is unavailable: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman --version exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    let version = output.first_nonempty();
    if version.is_empty() {
        return Err("podman --version returned no version text".to_owned());
    }
    Ok(version)
}

pub(crate) fn compose_version(runner: &dyn CommandRunner) -> Result<String, String> {
    let output = runner
        .capture("podman", &["compose".to_owned(), "version".to_owned()])
        .map_err(|error| format!("podman compose version could not run: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman compose version exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    let version = output.first_nonempty();
    if version.is_empty() {
        Ok("available".to_owned())
    } else {
        Ok(version)
    }
}

pub(crate) fn rootless(runner: &dyn CommandRunner) -> Result<bool, String> {
    let output = runner
        .capture(
            "podman",
            &[
                "info".to_owned(),
                "--format".to_owned(),
                "{{.Host.Security.Rootless}}".to_owned(),
            ],
        )
        .map_err(|error| format!("podman info could not run: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman info exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    let value = output.first_nonempty();
    match value.as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(format!(
            "podman info returned an unexpected rootless value: {other:?}"
        )),
    }
}

pub(crate) fn image_exists(runner: &dyn CommandRunner, image: &str) -> Result<bool, String> {
    exists(
        runner,
        &["image".to_owned(), "exists".to_owned(), image.to_owned()],
        "podman image exists",
    )
}

pub(crate) fn image_digest(runner: &dyn CommandRunner, image: &str) -> Result<String, String> {
    let output = runner
        .capture(
            "podman",
            &[
                "image".to_owned(),
                "inspect".to_owned(),
                image.to_owned(),
                "--format".to_owned(),
                "{{.Digest}}".to_owned(),
            ],
        )
        .map_err(|error| format!("podman image inspect could not run: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman image inspect exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    let digest = output.first_nonempty();
    if digest.is_empty() {
        return Err("podman image inspect returned no digest".to_owned());
    }
    if !valid_image_digest(&digest) {
        return Err(format!(
            "podman image inspect returned a non-sha256 digest: {:?}",
            factory_cli::text::one_line(&digest, 80)
        ));
    }
    Ok(digest)
}

pub(crate) fn valid_image_digest(digest: &str) -> bool {
    let Some(hex) = digest.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn container_exists(runner: &dyn CommandRunner, name: &str) -> Result<bool, String> {
    exists(
        runner,
        &["container".to_owned(), "exists".to_owned(), name.to_owned()],
        "podman container exists",
    )
}

pub(crate) fn container_state(
    runner: &dyn CommandRunner,
    name: &str,
) -> Result<Option<String>, String> {
    if !container_exists(runner, name)? {
        return Ok(None);
    }
    let state = inspect_format(runner, name, "{{.State.Status}}")?;
    if state.is_empty() {
        return Err("podman inspect returned no container state".to_owned());
    }
    Ok(Some(state))
}

pub(crate) fn container_label(
    runner: &dyn CommandRunner,
    name: &str,
    key: &str,
) -> Result<Option<String>, String> {
    if key.is_empty()
        || key.chars().any(|character| {
            !character.is_ascii_alphanumeric() && !matches!(character, '.' | '_' | '-')
        })
    {
        return Err("container label key is invalid".to_owned());
    }
    let format = format!("{{{{ index .Config.Labels \"{key}\" }}}}");
    let value = inspect_format(runner, name, &format)?;
    if value.is_empty() || value == "<no value>" || value == "<nil>" {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

pub(crate) fn inspect_format(
    runner: &dyn CommandRunner,
    name: &str,
    format: &str,
) -> Result<String, String> {
    let output = runner
        .capture(
            "podman",
            &[
                "inspect".to_owned(),
                "--format".to_owned(),
                format.to_owned(),
                name.to_owned(),
            ],
        )
        .map_err(|error| format!("podman inspect could not run: {error}"))?;
    if !output.success() {
        return Err(format!(
            "podman inspect exited with {}: {}",
            output.status_text(),
            output.diagnostic()
        ));
    }
    Ok(output.first_nonempty())
}

pub(crate) fn volume_exists(runner: &dyn CommandRunner, name: &str) -> Result<bool, String> {
    exists(
        runner,
        &["volume".to_owned(), "exists".to_owned(), name.to_owned()],
        "podman volume exists",
    )
}

pub(crate) fn run(runner: &dyn CommandRunner, args: &[String]) -> Result<String, String> {
    let output = runner
        .capture("podman", args)
        .map_err(|error| format!("podman {} could not run: {error}", operation(args)))?;
    if !output.success() {
        return Err(format!(
            "podman {} exited with {}: {}",
            operation(args),
            output.status_text(),
            output.diagnostic()
        ));
    }
    Ok(output.first_nonempty())
}

pub(crate) fn logs_follow(runner: &dyn CommandRunner, name: &str) -> Result<i32, String> {
    let args = vec!["logs".to_owned(), "--follow".to_owned(), name.to_owned()];
    runner
        .run_inherit("podman", &args)
        .map_err(|error| format!("podman logs could not run: {error}"))
}

pub(crate) fn validate_image_reference(image: &str) -> Result<(), String> {
    if image.is_empty() {
        return Err("FACTORY_IMAGE is empty".to_owned());
    }
    if image.starts_with('-') {
        return Err("FACTORY_IMAGE must not start with '-'".to_owned());
    }
    if image
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err("FACTORY_IMAGE must not contain whitespace or control characters".to_owned());
    }
    Ok(())
}

pub(crate) fn validate_container_name(name: &str) -> Result<(), String> {
    validate_resource_name("FACTORY_CONTAINER_NAME", name)
}

pub(crate) fn validate_volume_name(name: &str) -> Result<(), String> {
    validate_resource_name("FACTORY_VOLUME", name)
}

fn validate_resource_name(variable: &str, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(format!("{variable} is empty"));
    }
    if name.len() > 255 {
        return Err(format!("{variable} must be at most 255 characters"));
    }
    let mut characters = name.chars();
    let first = characters.next().expect("non-empty name");
    if !first.is_ascii_alphanumeric() {
        return Err(format!(
            "{variable} must start with an ASCII letter or digit"
        ));
    }
    if characters.any(|character| {
        !character.is_ascii_alphanumeric() && !matches!(character, '_' | '.' | '-')
    }) {
        return Err(format!(
            "{variable} may contain only ASCII letters, digits, '_', '.' and '-'"
        ));
    }
    Ok(())
}

fn exists(runner: &dyn CommandRunner, args: &[String], description: &str) -> Result<bool, String> {
    let output = runner
        .capture("podman", args)
        .map_err(|error| format!("{description} could not run: {error}"))?;
    if output.success() {
        return Ok(true);
    }
    if output.status_code == Some(1) {
        return Ok(false);
    }
    Err(format!(
        "{description} exited with {}: {}",
        output.status_text(),
        output.diagnostic()
    ))
}

fn operation(args: &[String]) -> String {
    args.iter().take(2).cloned().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::VecDeque};

    use factory_cli::command::{CommandOutput, CommandRunner};

    use super::{
        compose_version, image_digest, rootless, valid_image_digest, validate_container_name,
        validate_image_reference, validate_volume_name,
    };

    struct FakeRunner {
        captures: RefCell<VecDeque<Result<CommandOutput, String>>>,
    }

    impl FakeRunner {
        fn new(outputs: Vec<Result<CommandOutput, String>>) -> Self {
            Self {
                captures: RefCell::new(outputs.into_iter().collect()),
            }
        }
    }

    impl CommandRunner for FakeRunner {
        fn capture(&self, _program: &str, _args: &[String]) -> Result<CommandOutput, String> {
            self.captures
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err("unexpected capture".to_owned()))
        }

        fn run_inherit(&self, _program: &str, _args: &[String]) -> Result<i32, String> {
            Err("unexpected run".to_owned())
        }
    }

    fn ok(stdout: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput::new(Some(0), stdout, ""))
    }

    fn fail(stderr: &str) -> Result<CommandOutput, String> {
        Ok(CommandOutput::new(Some(1), "", stderr))
    }

    #[test]
    fn validates_image_references() {
        assert!(validate_image_reference("localhost/software-factory-core:dev").is_ok());
        assert!(validate_image_reference("registry.example/core@sha256:abc").is_ok());
        assert!(validate_image_reference("").is_err());
        assert!(validate_image_reference("-rm").is_err());
        assert!(validate_image_reference("core image").is_err());
    }

    #[test]
    fn validates_container_and_volume_names() {
        assert!(validate_container_name("factory-core").is_ok());
        assert!(validate_container_name("factory_core.dev-1").is_ok());
        assert!(validate_container_name("").is_err());
        assert!(validate_container_name("-core").is_err());
        assert!(validate_container_name("factory core").is_err());
        assert!(validate_container_name("factory/core").is_err());
        assert!(validate_volume_name("factory-core-data").is_ok());
        assert!(validate_volume_name("--force").is_err());
    }

    #[test]
    fn validates_sha256_digests() {
        let digest = format!("sha256:{}", "a".repeat(64));
        assert!(valid_image_digest(&digest));
        assert!(!valid_image_digest("sha256:abc"));
        assert!(!valid_image_digest("md5:abc"));
        assert!(!valid_image_digest(&format!("sha256:{}", "z".repeat(64))));
        assert!(!valid_image_digest(""));
    }

    #[test]
    fn image_digest_reports_present_missing_and_invalid_values() {
        let digest = format!("sha256:{}", "a".repeat(64));
        let runner = FakeRunner::new(vec![ok(&format!("{digest}\n"))]);
        assert_eq!(
            image_digest(&runner, "image").as_deref(),
            Ok(digest.as_str())
        );

        let runner = FakeRunner::new(vec![ok("")]);
        assert!(image_digest(&runner, "image").is_err());

        let runner = FakeRunner::new(vec![ok("not-a-digest\n")]);
        assert!(image_digest(&runner, "image").is_err());

        let runner = FakeRunner::new(vec![fail("image not found")]);
        assert!(image_digest(&runner, "image").is_err());
    }

    #[test]
    fn rootless_and_compose_parse_command_results() {
        let runner = FakeRunner::new(vec![ok("true\n")]);
        assert_eq!(rootless(&runner).as_ref(), Ok(&true));
        let runner = FakeRunner::new(vec![ok("false\n")]);
        assert_eq!(rootless(&runner).as_ref(), Ok(&false));
        let runner = FakeRunner::new(vec![ok("maybe\n")]);
        assert!(rootless(&runner).is_err());

        let runner = FakeRunner::new(vec![ok("")]);
        assert_eq!(compose_version(&runner).as_deref(), Ok("available"));
        let runner = FakeRunner::new(vec![fail("no provider")]);
        assert!(compose_version(&runner).is_err());
    }
}
