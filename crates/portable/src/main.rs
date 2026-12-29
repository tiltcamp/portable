mod access;
mod ai;
mod apps;
mod cli;
mod dream;
mod error;
mod home;
mod key;
mod memory;
mod operation;
mod programs;
mod server;
mod service;
mod store;
mod sync;
mod text;
mod tools;

fn main() -> std::process::ExitCode {
    match cli::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
