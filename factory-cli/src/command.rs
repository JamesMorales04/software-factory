use std::process::Command;

use crate::text::one_line;

const DIAGNOSTIC_LIMIT: usize = 400;

/// Bounded result of a captured child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    pub fn new(
        status_code: Option<i32>,
        stdout: impl Into<Vec<u8>>,
        stderr: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            status_code,
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    pub fn success(&self) -> bool {
        self.status_code == Some(0)
    }

    pub fn first_nonempty(&self) -> String {
        let stdout = String::from_utf8_lossy(&self.stdout).trim().to_owned();
        if stdout.is_empty() {
            String::from_utf8_lossy(&self.stderr).trim().to_owned()
        } else {
            stdout
        }
    }

    pub fn diagnostic(&self) -> String {
        let stderr = String::from_utf8_lossy(&self.stderr);
        let stderr = stderr.trim();
        if stderr.is_empty() {
            "(no diagnostic)".to_owned()
        } else {
            one_line(stderr, DIAGNOSTIC_LIMIT)
        }
    }

    pub fn status_text(&self) -> String {
        match self.status_code {
            Some(code) => format!("exit code {code}"),
            None => "terminated by signal".to_owned(),
        }
    }
}

/// Narrow port for every external command the CLI or launcher runs.
///
/// Doctor uses [`CommandRunner::capture`] for read-only probes. The Windows
/// launcher uses [`CommandRunner::run_inherit`] only for the final
/// `wsl.exe ... factory ...` call so stdout/stderr stream and the exit code is
/// propagated. Tests substitute scripted runners instead of executing Podman or
/// Windows binaries.
pub trait CommandRunner {
    fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, String>;

    fn run_inherit(&self, program: &str, args: &[String]) -> Result<i32, String>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn capture(&self, program: &str, args: &[String]) -> Result<CommandOutput, String> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|error| format!("cannot execute {program}: {error}"))?;
        Ok(CommandOutput {
            status_code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn run_inherit(&self, program: &str, args: &[String]) -> Result<i32, String> {
        let status = Command::new(program)
            .args(args)
            .status()
            .map_err(|error| format!("cannot execute {program}: {error}"))?;
        Ok(status.code().unwrap_or(1))
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandOutput, CommandRunner, SystemRunner};

    #[test]
    fn command_output_helpers_are_bounded_and_prefer_stdout() {
        let output = CommandOutput::new(Some(1), "stdout text\n", "stderr text\n");
        assert!(!output.success());
        assert_eq!(output.first_nonempty(), "stdout text");
        assert_eq!(output.diagnostic(), "stderr text");
        assert_eq!(output.status_text(), "exit code 1");

        let empty =
            CommandOutput::new(None, "", format!("line one\nline two {}", "x".repeat(1000)));
        assert!(empty.first_nonempty().starts_with("line one\nline two"));
        let diagnostic = empty.diagnostic();
        assert!(!diagnostic.contains('\n'));
        assert!(diagnostic.len() <= 403);
        assert_eq!(empty.status_text(), "terminated by signal");
    }

    #[test]
    fn system_runner_reports_missing_executables_as_errors() {
        let runner = SystemRunner;
        let error = runner
            .capture(
                "factory-test-command-that-does-not-exist",
                &["--version".to_owned()],
            )
            .expect_err("missing command");
        assert!(error.contains("cannot execute"), "{error}");
    }

    #[test]
    fn system_runner_captures_exit_code_and_output() {
        let runner = SystemRunner;
        let output = runner
            .capture("sh", &["-c".to_owned(), "printf ok; exit 7".to_owned()])
            .expect("capture sh");
        assert_eq!(output.status_code, Some(7));
        assert_eq!(output.stdout, b"ok");
        let streamed = runner
            .run_inherit("sh", &["-c".to_owned(), "exit 3".to_owned()])
            .expect("run sh");
        assert_eq!(streamed, 3);
    }
}
