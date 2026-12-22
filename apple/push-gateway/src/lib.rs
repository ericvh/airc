//! Turns push handles into Apple push notifications.
//!
//! The application registers its device token and gets a push handle: the
//! token sealed under a key that only the gateway holds. It gives the
//! handle to mailboxes, which post it here when the device should wake. The
//! gateway stores no tokens. Every notification has the same text, because
//! nobody but the device can read the message.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

mod apns;
mod handle;

pub use apns::{Apns, Application, SigningKey};
pub use handle::HandleKey;

/// Largest request body, in bytes.
const MAX_BODY_BYTES: usize = 2048;
/// A device in several mailboxes is asked for by each. Requests this close
/// to an accepted one need no second notification.
const QUIET: Duration = Duration::from_secs(20);
/// Most devices remembered for [`QUIET`].
const MAX_RECENT: usize = 100_000;

/// Which of Apple's servers knows a device token: `development` for a build
/// run from Xcode, `production` for `TestFlight` and the App Store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    /// Apple's sandbox server.
    Development,
    /// Apple's production server.
    Production,
}

/// A device token as Apple issued it, for one environment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Device {
    /// The server that knows the token.
    pub environment: Environment,
    /// The token's bytes.
    pub token: Vec<u8>,
}

/// Why the gateway could not start.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The signing key is not a PKCS#8 P-256 key in PEM, as Apple gives it.
    #[error("the APNs signing key is not a .p8 file from Apple")]
    SigningKey,
    /// The handle key file has another length.
    #[error("the handle key file does not hold 32 bytes")]
    HandleKey,
    /// The random generator failed.
    #[error("no random bytes are available")]
    Random,
    /// The HTTP client could not start.
    #[error(transparent)]
    Client(#[from] reqwest::Error),
    /// A file or socket operation failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Unix time in seconds.
#[allow(
    clippy::disallowed_methods,
    reason = "the workspace's clocks are not dependencies here"
)]
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

struct Gateway {
    key: HandleKey,
    apns: Apns,
    /// When each device was last notified, Unix seconds.
    recent: Mutex<HashMap<Device, u64>>,
}

impl Gateway {
    /// Claims the notification of `device` at `now`. False if it had one
    /// within [`QUIET`].
    fn claim(&self, device: &Device, now: u64) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        let quiet = |at: &u64| now.saturating_sub(*at) < QUIET.as_secs();
        if recent.get(device).is_some_and(quiet) {
            return false;
        }
        if recent.len() >= MAX_RECENT {
            recent.retain(|_, at| quiet(at));
        }
        if recent.len() < MAX_RECENT {
            recent.insert(device.clone(), now);
        }
        true
    }

    fn release(&self, device: &Device) {
        self.recent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(device);
    }
}

#[derive(Deserialize)]
struct Register {
    /// The device token in hexadecimal.
    token: String,
    environment: Environment,
}

#[derive(Serialize)]
struct Registered {
    handle: String,
}

#[derive(Deserialize)]
struct Push {
    handle: String,
}

/// The gateway's HTTP interface. Put it behind a server that ends TLS.
pub fn router(key: HandleKey, apns: Apns) -> Router {
    Router::new()
        .route("/v1/register", post(register))
        .route("/v1/push", post(push))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(Arc::new(Gateway {
            key,
            apns,
            recent: Mutex::default(),
        }))
}

async fn register(
    State(gateway): State<Arc<Gateway>>,
    Json(request): Json<Register>,
) -> Result<Json<Registered>, StatusCode> {
    let token = handle::token_bytes(&request.token).ok_or(StatusCode::BAD_REQUEST)?;
    if !gateway.apns.serves(request.environment) {
        return Err(StatusCode::NOT_FOUND);
    }
    let device = Device {
        environment: request.environment,
        token,
    };
    let handle = gateway
        .key
        .seal(&device, now())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(Registered { handle }))
}

/// `204` once Apple accepted the notification or a recent one stands for
/// it, `410` when the handle no longer reaches a device, `502` when Apple
/// could not be asked.
async fn push(State(gateway): State<Arc<Gateway>>, Json(request): Json<Push>) -> StatusCode {
    let now = now();
    let Some(device) = gateway.key.open(&request.handle, now) else {
        return StatusCode::GONE;
    };
    if !gateway.claim(&device, now) {
        return StatusCode::NO_CONTENT;
    }
    match gateway.apns.notify(&device, now).await {
        apns::Outcome::Accepted => StatusCode::NO_CONTENT,
        apns::Outcome::Unregistered => StatusCode::GONE,
        apns::Outcome::Failed => {
            gateway.release(&device);
            StatusCode::BAD_GATEWAY
        }
    }
}
