//! `airc-push-gateway`: runs the push gateway until it is interrupted.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use airc_push_gateway::{Apns, Application, Error, HandleKey, SigningKey, router};
use clap::Parser;

/// Notify iPhone, iPad and Vision Pro devices for `AiRC` mailboxes.
#[derive(Parser)]
struct Options {
    /// Address to serve plain HTTP on. Put a server that ends TLS before it.
    #[arg(long, env = "AIRC_PUSH_LISTEN", default_value = "127.0.0.1:8787")]
    listen: SocketAddr,
    /// The `.p8` push signing key for the sandbox environment, which builds
    /// run from Xcode use.
    #[arg(
        long,
        env = "AIRC_PUSH_DEVELOPMENT_KEY",
        requires = "development_key_id",
        required_unless_present = "production_key"
    )]
    development_key: Option<PathBuf>,
    /// The ID of the sandbox key.
    #[arg(long, env = "AIRC_PUSH_DEVELOPMENT_KEY_ID")]
    development_key_id: Option<String>,
    /// The `.p8` push signing key for the production environment, which
    /// `TestFlight` and the App Store use.
    #[arg(long, env = "AIRC_PUSH_PRODUCTION_KEY", requires = "production_key_id")]
    production_key: Option<PathBuf>,
    /// The ID of the production key.
    #[arg(long, env = "AIRC_PUSH_PRODUCTION_KEY_ID")]
    production_key_id: Option<String>,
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

fn signing_key(path: Option<PathBuf>, id: Option<String>) -> Result<Option<SigningKey>, Error> {
    path.zip(id)
        .map(|(path, id)| SigningKey::new(&std::fs::read_to_string(path)?, &id))
        .transpose()
}

async fn serve(options: Options) -> Result<(), Error> {
    let application = Application {
        team_id: options.team_id,
        topic: options.topic,
        development: signing_key(options.development_key, options.development_key_id)?,
        production: signing_key(options.production_key, options.production_key_id)?,
    };
    let key = HandleKey::open_or_create(&options.handle_key)?;
    let service = router(key, Apns::new(application, None)?);
    let listener = tokio::net::TcpListener::bind(options.listen).await?;
    tracing::info!(address = %listener.local_addr()?, "push gateway listening");
    axum::serve(listener, service)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
