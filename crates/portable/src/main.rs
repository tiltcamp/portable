mod ai;
mod cli;
mod connect;
mod dreaming;
mod mcp;
mod runtime;
mod server;
mod service;
mod setup;
mod vault;
mod web;

fn main() -> std::process::ExitCode {
    match cli::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
