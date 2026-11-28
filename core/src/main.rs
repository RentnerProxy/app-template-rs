use std::process::ExitCode;

/// The app sandbox counts threads against `processLimit`, so the backend runs on one thread with
/// a small pool for blocking file writes.
const BLOCKING_THREADS: usize = 2;

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(BLOCKING_THREADS)
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Greeting app could not start its runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(app::run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // The platform discards stderr; the local dev runtime shows it. No message carries
            // the bootstrap or its credentials.
            eprintln!("Greeting app stopped: {error}");
            ExitCode::FAILURE
        }
    }
}
