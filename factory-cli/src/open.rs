use std::{env, time::Duration};

use factory_cli::command::{CommandRunner, SystemRunner};

use crate::{config, core_client::get_health, core_url::CoreUrl, failure::Failure};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) fn run() -> u8 {
    match execute() {
        Ok(()) => 0,
        Err(failure) => {
            eprintln!("factory open: {}", failure.message);
            failure.code
        }
    }
}

fn execute() -> Result<(), Failure> {
    let raw_url = config::core_url().map_err(Failure::usage)?;
    let url = CoreUrl::parse(&raw_url).map_err(|error| {
        Failure::usage(format!("invalid FACTORY_CORE_URL {raw_url:?}: {error}"))
    })?;
    match get_health(&url, HEALTH_TIMEOUT) {
        Ok(response) if response.status == 200 => {}
        Ok(response) => {
            return Err(Failure::operation(format!(
                "Core is not healthy at {url} (HTTP {}); run 'factory start' first",
                response.status
            )));
        }
        Err(error) => {
            return Err(Failure::operation(format!(
                "Core is not reachable at {url} ({error}); run 'factory start' first"
            )));
        }
    }
    println!("Factory Office: {url}");
    let runner = SystemRunner;
    match open_in_browser(&url.to_string(), &browser_candidates(), &runner) {
        Ok(true) => Ok(()),
        Ok(false) => {
            println!("Open this address in your browser: {url}");
            Ok(())
        }
        Err(error) => {
            println!("Open this address in your browser: {url}");
            Err(Failure::operation(error))
        }
    }
}

fn browser_candidates() -> Vec<(&'static str, Vec<String>)> {
    browser_candidates_for(env::var_os("WSL_DISTRO_NAME"))
}

fn browser_candidates_for(
    wsl_distro: Option<std::ffi::OsString>,
) -> Vec<(&'static str, Vec<String>)> {
    if wsl_distro.is_some_and(|value| !value.is_empty()) {
        return vec![("wslview", vec![]), ("explorer.exe", vec![])];
    }
    if cfg!(target_os = "macos") {
        return vec![("open", vec![])];
    }
    vec![("xdg-open", vec![])]
}

fn open_in_browser(
    url: &str,
    candidates: &[(&'static str, Vec<String>)],
    runner: &dyn CommandRunner,
) -> Result<bool, String> {
    let mut attempted = false;
    let mut last_failure: Option<String> = None;
    for (program, extra_args) in candidates {
        let mut args = extra_args.clone();
        args.push(url.to_owned());
        match runner.run_inherit(program, &args) {
            Ok(0) => return Ok(true),
            Ok(code) => {
                attempted = true;
                last_failure = Some(format!("{program} exited with code {code}"));
            }
            Err(_error) => {
                // Opener not installed or not runnable; try the next candidate.
            }
        }
    }
    if attempted {
        Err(last_failure.unwrap_or_else(|| "browser opener failed".to_owned()))
    } else {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::VecDeque};

    use factory_cli::command::{CommandOutput, CommandRunner};

    use super::{browser_candidates_for, open_in_browser};

    struct FakeRunner {
        outcomes: RefCell<VecDeque<Result<i32, String>>>,
        calls: RefCell<Vec<String>>,
    }

    impl FakeRunner {
        fn new(outcomes: Vec<Result<i32, String>>) -> Self {
            Self {
                outcomes: RefCell::new(outcomes.into_iter().collect()),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl CommandRunner for FakeRunner {
        fn capture(&self, _program: &str, _args: &[String]) -> Result<CommandOutput, String> {
            Err("unused".to_owned())
        }

        fn run_inherit(&self, program: &str, args: &[String]) -> Result<i32, String> {
            self.calls
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            self.outcomes
                .borrow_mut()
                .pop_front()
                .unwrap_or(Err("missing".to_owned()))
        }
    }

    #[test]
    fn selects_wsl_and_native_openers() {
        let wsl = browser_candidates_for(Some("Ubuntu".into()));
        assert_eq!(wsl[0].0, "wslview");
        assert_eq!(wsl[1].0, "explorer.exe");
        let native = browser_candidates_for(None);
        assert!(!native.is_empty());
        assert!(native[0].1.is_empty());
    }

    #[test]
    fn tries_candidates_in_order_and_reports_unavailable_openers() {
        let url = "http://127.0.0.1:8765";
        let candidates = [("wslview", vec![]), ("explorer.exe", vec![])];
        let runner = FakeRunner::new(vec![Err("missing".to_owned()), Ok(0)]);
        assert_eq!(open_in_browser(url, &candidates, &runner), Ok(true));
        assert_eq!(
            runner.calls.borrow().as_slice(),
            &[format!("wslview {url}"), format!("explorer.exe {url}"),]
        );

        let runner = FakeRunner::new(vec![Err("missing".to_owned()), Err("missing".to_owned())]);
        assert_eq!(open_in_browser(url, &candidates, &runner), Ok(false));

        let runner = FakeRunner::new(vec![Ok(3), Err("missing".to_owned())]);
        let error = open_in_browser(url, &candidates, &runner).expect_err("nonzero opener");
        assert!(error.contains("exited with code 3"), "{error}");
    }
}
