//! `bitmesh-node`: the testbench launcher. Production nodes run on Android (phase 8), so production stops here.
use std::process::ExitCode;

use bitmesh_app::control_api::router;
use bitmesh_app::launcher::{launch, LauncherEnv, LauncherError};
use bitmesh_app::mode::Mode;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> ExitCode {
    let env = match LauncherEnv::read(&|k| std::env::var(k).ok()) {
        Ok(e) => e,
        Err(e @ LauncherError::NotBuilt) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("bitmesh-node: {e}");
            return ExitCode::from(2);
        }
    };
    let shutdown = CancellationToken::new();
    let launched = match launch(&env, shutdown.clone()).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bitmesh-node: {e}");
            return ExitCode::from(1);
        }
    };
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", env.control_port)).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bitmesh-node: control port {}: {e}", env.control_port);
            return ExitCode::from(1);
        }
    };
    println!("bitmesh-node: {} nodes running, control API on http://127.0.0.1:{}", launched.sim.nodes.len(), env.control_port);
    if let Some(f) = &launched.run_folder {
        println!("bitmesh-node: run folder {}", f.display());
    }
    let app = router(Mode::Testbench, Some(launched.sim.clone()));
    let stop = shutdown.clone();
    let served = axum::serve(listener, app).with_graceful_shutdown(async move {
        let _ = tokio::signal::ctrl_c().await;
        stop.cancel();
    });
    if let Err(e) = served.await {
        eprintln!("bitmesh-node: control API: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
