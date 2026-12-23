//! Windows-targeted launcher for the Linux/WSL2 `factory` CLI.
//!
//! All policy and command construction lives in the cross-platform
//! `factory_cli::windows_launcher` module. This file only supplies the real
//! Windows process runner (with an allowlisted environment) and the entrypoint.

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if matches!(first.as_deref(), Some("--help" | "-h")) && args.next().is_none() {
        print!("{}", factory_cli::windows_launcher::LAUNCHER_HELP);
        return std::process::ExitCode::SUCCESS;
    }
    eprintln!(
        "factory-launcher: this binary is the Windows launcher; on Linux/WSL2 run the Linux 'factory' binary directly"
    );
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
mod windows_entry {
    use std::process::ExitCode;

    use factory_cli::{
        command::{CommandOutput, CommandRunner},
        windows_launcher::{
            ENV_WINDOWS_CWD, LAUNCHER_HELP, forwarded_windows_environment, parse_launcher,
            run_launcher,
        },
    };

    struct WindowsRunner;

    fn current_environment() -> Vec<(String, String)> {
        std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .collect()
    }

    impl CommandRunner for WindowsRunner {
        fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
            let mut command = std::process::Command::new(program);
            command.args(args).env_clear();
            for (key, value) in forwarded_windows_environment(&current_environment()) {
                command.env(key, value);
            }
            let output = command
                .output()
                .map_err(|error| format!("cannot execute {program}: {error}"))?;
            Ok(CommandOutput::new(
                output.status.code(),
                output.stdout,
                output.stderr,
            ))
        }

        fn run_inherit(&self, program: &str, args: &[String]) -> Result<i32, String> {
            let mut command = std::process::Command::new(program);
            command.args(args).env_clear();
            for (key, value) in forwarded_windows_environment(&current_environment()) {
                command.env(key, value);
            }
            let status = command
                .status()
                .map_err(|error| format!("cannot execute {program}: {error}"))?;
            Ok(status.code().unwrap_or(1))
        }
    }

    pub(super) fn main() -> ExitCode {
        let args = match std::env::args()
            .skip(1)
            .map(|argument| {
                argument
                    .into_string()
                    .map_err(|_| "argument is not valid UTF-8".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(args) => args,
            Err(error) => {
                eprintln!("factory-launcher: {error}");
                return ExitCode::from(2);
            }
        };
        let environment = current_environment();
        let parsed = match parse_launcher(&args, &environment) {
            Ok(parsed) => parsed,
            Err(error) => {
                eprintln!("factory-launcher: {error}");
                return ExitCode::from(2);
            }
        };
        if matches!(
            &parsed.action,
            factory_cli::windows_launcher::LauncherAction::Help
        ) {
            print!("{LAUNCHER_HELP}");
            return ExitCode::SUCCESS;
        }
        let cwd = environment
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(ENV_WINDOWS_CWD))
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|path| path.to_string_lossy().into_owned())
            });
        let Some(cwd) = cwd else {
            eprintln!("factory-launcher: cannot determine the caller working directory");
            return ExitCode::from(1);
        };
        let runner = WindowsRunner;
        let code = run_launcher(&runner, &parsed, &cwd, &mut |line| println!("{line}"));
        ExitCode::from(code.clamp(0, 255) as u8)
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows_entry::main()
}
