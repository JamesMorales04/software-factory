use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    factory_native::environment_builder::cli::run(env::args().skip(1))
}
