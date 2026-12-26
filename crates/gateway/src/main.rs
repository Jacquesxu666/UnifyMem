use std::sync::Arc;
use unifymem_core::UnifyMemConfig;
use unifymem_gateway::{serve_with_state, GatewayState};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "unifymem_gateway=info,tower_http=info".into()),
        )
        .init();

    let cfg_path = UnifyMemConfig::default_config_path();
    let config = UnifyMemConfig::load_or_default(&cfg_path);
    let state = Arc::new(GatewayState::new_with_config_path(config, Some(cfg_path)));

    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down UnifyMem gateway");
    };

    if let Err(err) = serve_with_state(state, shutdown).await {
        tracing::error!("UnifyMem gateway exited with error: {err}");
        std::process::exit(1);
    }
}
