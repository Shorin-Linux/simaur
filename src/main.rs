//! The command. Everything it does is the library's, but for asking, telling, and who does it.

mod cli;

fn main() -> std::process::ExitCode { cli::main().into() }
