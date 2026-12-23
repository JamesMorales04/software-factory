use std::path::PathBuf;

use crate::config::{CONTAINER_BIND, CONTAINER_DATABASE, CORE_CONTAINER_PORT};

pub(crate) const CORE_MODEL_ENV_LABEL: &str = "factory.core-model-env-fingerprint";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunSpec<'a> {
    pub(crate) name: &'a str,
    pub(crate) image: &'a str,
    pub(crate) volume: &'a str,
    pub(crate) env_file: &'a str,
    pub(crate) core_model_env_file: Option<&'a str>,
    pub(crate) core_model_fingerprint: &'a str,
    pub(crate) host_port: u16,
    pub(crate) project_roots: &'a [PathBuf],
}

pub(crate) fn run_args(spec: &RunSpec<'_>) -> Vec<String> {
    let mut args = vec![
        "run".to_owned(),
        "--pull=never".to_owned(),
        "--detach".to_owned(),
        "--init".to_owned(),
        "--name".to_owned(),
        spec.name.to_owned(),
        "--publish".to_owned(),
        format!("127.0.0.1:{}:{CORE_CONTAINER_PORT}", spec.host_port),
        "--volume".to_owned(),
        format!("{}:/data", spec.volume),
        "--read-only".to_owned(),
        "--tmpfs".to_owned(),
        "/tmp".to_owned(),
        "--cap-drop=ALL".to_owned(),
        "--security-opt".to_owned(),
        "no-new-privileges".to_owned(),
        "--network=podman".to_owned(),
        "--env-file".to_owned(),
        spec.env_file.to_owned(),
    ];
    if let Some(core_model_env_file) = spec.core_model_env_file {
        args.push("--env-file".to_owned());
        args.push(core_model_env_file.to_owned());
    }
    args.extend([
        "--label".to_owned(),
        format!("{CORE_MODEL_ENV_LABEL}={}", spec.core_model_fingerprint),
        "--env".to_owned(),
        format!("FACTORY_BIND={CONTAINER_BIND}"),
        "--env".to_owned(),
        "FACTORY_CONTAINER_MODE=1".to_owned(),
        "--env".to_owned(),
        format!("FACTORY_DATABASE={CONTAINER_DATABASE}"),
        spec.image.to_owned(),
    ]);
    if !spec.project_roots.is_empty() {
        args.insert(4, "--userns=keep-id:uid=10001,gid=10001".to_owned());
        let insert_at = args
            .iter()
            .position(|argument| argument == "--read-only")
            .unwrap_or(args.len());
        for root in spec.project_roots.iter().rev() {
            let path = root.to_string_lossy().into_owned();
            args.splice(
                insert_at..insert_at,
                ["--volume".to_owned(), format!("{path}:{path}:ro")],
            );
        }
    }
    args
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartAction {
    Create,
    ReuseRunning,
    Replace,
}

pub(crate) fn start_action(state: Option<&str>) -> StartAction {
    match state {
        Some("running") => StartAction::ReuseRunning,
        Some(_) => StartAction::Replace,
        None => StartAction::Create,
    }
}

pub(crate) fn start_decision(
    state: Option<&str>,
    token_file_created: bool,
    current_fingerprint: Option<&str>,
    expected_fingerprint: &str,
) -> StartAction {
    match state {
        Some("running")
            if token_file_created || current_fingerprint != Some(expected_fingerprint) =>
        {
            StartAction::Replace
        }
        _ => start_action(state),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VolumeAction {
    Create,
    Reuse,
}

pub(crate) fn volume_action(exists: bool) -> VolumeAction {
    if exists {
        VolumeAction::Reuse
    } else {
        VolumeAction::Create
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        CORE_MODEL_ENV_LABEL, RunSpec, StartAction, VolumeAction, run_args, start_action,
        start_decision, volume_action,
    };

    fn spec() -> RunSpec<'static> {
        RunSpec {
            name: "factory-core",
            image: "localhost/software-factory-core:dev",
            volume: "factory-core-data",
            env_file: "/home/operator/.config/factory/core.env",
            core_model_env_file: None,
            core_model_fingerprint: "unset",
            host_port: 8765,
            project_roots: &[],
        }
    }

    #[test]
    fn builds_the_restricted_container_arguments() {
        assert_eq!(
            run_args(&spec()),
            vec![
                "run",
                "--pull=never",
                "--detach",
                "--init",
                "--name",
                "factory-core",
                "--publish",
                "127.0.0.1:8765:8765",
                "--volume",
                "factory-core-data:/data",
                "--read-only",
                "--tmpfs",
                "/tmp",
                "--cap-drop=ALL",
                "--security-opt",
                "no-new-privileges",
                "--network=podman",
                "--env-file",
                "/home/operator/.config/factory/core.env",
                "--label",
                "factory.core-model-env-fingerprint=unset",
                "--env",
                "FACTORY_BIND=0.0.0.0:8765",
                "--env",
                "FACTORY_CONTAINER_MODE=1",
                "--env",
                "FACTORY_DATABASE=/data/factory.sqlite",
                "localhost/software-factory-core:dev",
            ]
        );
    }

    #[test]
    fn never_uses_host_networking_or_the_podman_socket() {
        let args = run_args(&spec());
        assert!(!args.iter().any(|argument| argument == "--network=host"));
        assert!(!args.iter().any(|argument| argument.contains("podman.sock")));
        assert!(!args.iter().any(|argument| argument == "--privileged"));
        let explicit_env: Vec<&str> = args
            .iter()
            .enumerate()
            .filter(|(_, argument)| argument.as_str() == "--env")
            .filter_map(|(index, _)| args.get(index + 1).map(String::as_str))
            .collect();
        assert_eq!(
            explicit_env,
            vec![
                "FACTORY_BIND=0.0.0.0:8765",
                "FACTORY_CONTAINER_MODE=1",
                "FACTORY_DATABASE=/data/factory.sqlite",
            ]
        );
        assert!(
            !args
                .iter()
                .any(|argument| argument.contains("FACTORY_PROVIDER"))
        );
    }

    #[test]
    fn forwards_only_the_core_model_env_file_and_a_config_fingerprint() {
        let mut custom = spec();
        custom.core_model_env_file = Some("/home/operator/.config/factory/model.env");
        custom.core_model_fingerprint = "abc123";
        let args = run_args(&custom);
        assert_eq!(
            args.iter()
                .filter(|argument| argument.as_str() == "--env-file")
                .count(),
            2
        );
        let env_files: Vec<&str> = args
            .windows(2)
            .filter(|window| window[0] == "--env-file")
            .map(|window| window[1].as_str())
            .collect();
        assert_eq!(
            env_files,
            vec![
                "/home/operator/.config/factory/core.env",
                "/home/operator/.config/factory/model.env",
            ]
        );
        assert!(args.contains(&format!("{CORE_MODEL_ENV_LABEL}=abc123")));
        assert!(
            !args
                .iter()
                .any(|argument| argument == "FACTORY_CORE_MODEL_ENV_FILE")
        );
        assert!(
            !args
                .iter()
                .any(|argument| argument.contains("FACTORY_PROVIDER_ENV_FILE"))
        );
    }

    #[test]
    fn does_not_add_a_second_env_file_when_the_model_route_is_unset() {
        let args = run_args(&spec());
        assert_eq!(
            args.iter()
                .filter(|argument| argument.as_str() == "--env-file")
                .count(),
            1
        );
    }

    #[test]
    fn mounts_only_explicit_project_roots_read_only_with_a_matching_user_map() {
        let roots = vec![PathBuf::from("/srv/projects/alpha")];
        let mut spec = spec();
        spec.project_roots = &roots;
        let args = run_args(&spec);
        assert!(args.contains(&"--userns=keep-id:uid=10001,gid=10001".to_owned()));
        assert!(args.contains(&"/srv/projects/alpha:/srv/projects/alpha:ro".to_owned()));
        assert_eq!(
            args.iter()
                .filter(|argument| argument.starts_with("/srv/projects/"))
                .count(),
            1
        );
    }

    #[test]
    fn uses_the_configured_host_port_for_loopback_publication() {
        let mut custom = spec();
        custom.host_port = 9123;
        let args = run_args(&custom);
        let publish = args
            .windows(2)
            .find(|window| window[0] == "--publish")
            .map(|window| window[1].as_str());
        assert_eq!(publish, Some("127.0.0.1:9123:8765"));
    }

    #[test]
    fn start_is_idempotent_for_a_running_container() {
        assert_eq!(start_action(None), StartAction::Create);
        assert_eq!(start_action(Some("running")), StartAction::ReuseRunning);
        assert_eq!(start_action(Some("exited")), StartAction::Replace);
        assert_eq!(start_action(Some("created")), StartAction::Replace);
    }

    #[test]
    fn replaces_a_running_container_when_its_config_fingerprint_differs() {
        assert_eq!(
            start_decision(Some("running"), false, Some("abc"), "abc"),
            StartAction::ReuseRunning
        );
        assert_eq!(
            start_decision(Some("running"), false, Some("old"), "new"),
            StartAction::Replace
        );
        assert_eq!(
            start_decision(Some("running"), false, None, "unset"),
            StartAction::Replace
        );
        assert_eq!(
            start_decision(Some("running"), true, Some("abc"), "abc"),
            StartAction::Replace
        );
        assert_eq!(
            start_decision(Some("exited"), false, Some("old"), "new"),
            StartAction::Replace
        );
        assert_eq!(
            start_decision(None, false, None, "new"),
            StartAction::Create
        );
    }

    #[test]
    fn reuses_an_existing_data_volume() {
        assert_eq!(volume_action(true), VolumeAction::Reuse);
        assert_eq!(volume_action(false), VolumeAction::Create);
    }
}
