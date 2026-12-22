//! `airc-push-gateway`: runs the push gateway until it is interrupted.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use airc_push_gateway::{Apns, Credentials, Error, HandleKey, router};
use clap::Parser;

/// Notify iPhone, iPad and Vision Pro devices for `AiRC` mailboxes.
#[derive(Parser)]
struct Options {
    /// Address to serve plain HTTP on. Put a server that ends TLS before it.
    #[arg(long, env = "AIRC_PUSH_LISTEN", default_value = "127.0.0.1:8787")]
    listen: SocketAddr,
    /// The `.p8` push signing key from Apple's developer site.
    #[arg(long, env = "AIRC_PUSH_APNS_KEY")]
    apns_key: PathBuf,
    /// The ID of that key.
    #[arg(long, env = "AIRC_PUSH_KEY_ID")]
    key_id: String,
    /// The ID of the developer team that signs the application.
    #[arg(long, env = "AIRC_PUSH_TEAM_ID")]
    team_id: String,
    /// The application's bundle ID.
    #[arg(long, env = "AIRC_PUSH_TOPIC")]
    topic: String,
    /// The key that seals push handles. Created if the file is missing.
    #[arg(long, env = "AIRC_PUSH_HANDLE_KEY")]
    handle_key: PathBuf,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    match serve(Options::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("airc-push-gateway: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(options: Options) -> Result<(), Error> {
    let p8 = std::fs::read_to_string(&options.apns_key)?;
    let credentials = Credentials::new(&p8, &options.key_id, &options.team_id, &options.topic)?;
    let key = HandleKey::open_or_create(&options.handle_key)?;
    let service = router(key, Apns::new(credentials, None)?);
    let listener = tokio::net::TcpListener::bind(options.listen).await?;
    tracing::info!(address = %listener.local_addr()?, "push gateway listening");
    axum::serve(listener, service)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
