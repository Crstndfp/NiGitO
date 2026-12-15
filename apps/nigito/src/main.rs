use std::path::PathBuf;

use tracing_subscriber::EnvFilter;

fn main() {
    // Sub-millisecond IPC entrypoint when Git invokes NiGiTo as GIT_ASKPASS.
    if let Some(exit_code) = nigito_security::try_handle_askpass_invocation() {
        std::process::exit(exit_code);
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    // Open any repository paths passed via CLI arguments (or current directory if it's a Git repo).
    let mut initial_repos: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if initial_repos.is_empty()
        && let Ok(cwd) = std::env::current_dir()
        && cwd.join(".git").exists()
    {
        initial_repos.push(cwd);
    }

    tracing::info!(repos = initial_repos.len(), "launching NiGiTo desktop client");
    nigito_ui::launch_desktop_app(initial_repos);
}
