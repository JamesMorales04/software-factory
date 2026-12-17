//! Canonical entrypoints for the stage-telemetry generated contract and focused
//! Office checks. The scripts detect whether they already run in the canonical
//! development container; xtask never starts another container from inside it.

use std::process::Command;

use crate::process::run;

fn script(path: &str) -> Result<(), String> {
    let mut command = Command::new("bash");
    command.arg(path);
    run(command)
}

pub(crate) fn codegen() -> Result<(), String> {
    script("scripts/ci/check-stage-telemetry-generated.sh")
}

pub(crate) fn node() -> Result<(), String> {
    script("scripts/ci/check-stage-telemetry-node.sh")
}

pub(crate) fn both() -> Result<(), String> {
    codegen()?;
    node()
}
