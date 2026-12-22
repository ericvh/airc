//! Requests to the Apple Push Notification service.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::json;

use crate::{Device, Environment, Error};

/// Apple refuses provider tokens older than an hour, and more than one new
/// token in 20 minutes.
const PROVIDER_TOKEN_SECS: u64 = 40 * 60;
/// How long Apple keeps a notification for a device it cannot reach.
const EXPIRY_SECS: u64 = 24 * 60 * 60;
const TIMEOUT: Duration = Duration::from_secs(8);

/// A push signing key. Apple's keys work in one environment, except those
/// created before it introduced that limit.
pub struct SigningKey {
    /// The ten-character ID of the key.
    key_id: String,
    signer: EcdsaKeyPair,
    /// The provider token in use and when it was issued.
    token: Mutex<Option<(u64, String)>>,
}

impl SigningKey {
    /// Reads the text of the `.p8` file that Apple gives for the key.
    pub fn new(p8: &str, key_id: &str) -> Result<Self, Error> {
        let base64: String = p8
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("-----"))
            .collect();
        let der = BASE64_STANDARD
            .decode(base64)
            .map_err(|_| Error::SigningKey)?;
        let signer = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der)
            .map_err(|_| Error::SigningKey)?;
        Ok(Self {
            key_id: key_id.to_owned(),
            signer,
            token: Mutex::default(),
        })
    }

    /// The provider token of `team_id` to use at `now`.
    fn provider_token(&self, team_id: &str, now: u64) -> Option<String> {
        let mut held = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((issued, token)) = &*held
            && now.saturating_sub(*issued) < PROVIDER_TOKEN_SECS
        {
            return Some(token.clone());
        }
        let token = self.sign(team_id, now)?;
        *held = Some((now, token.clone()));
        Some(token)
    }

    /// A provider token issued at `now`: a JWT signed with ES256.
    fn sign(&self, team_id: &str, now: u64) -> Option<String> {
        let part =
            |value: serde_json::Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string().as_bytes());
        let signed = format!(
            "{}.{}",
            part(json!({ "alg": "ES256", "kid": self.key_id })),
            part(json!({ "iss": team_id, "iat": now })),
        );
        let signature = self
            .signer
            .sign(&SystemRandom::new(), signed.as_bytes())
            .ok()?;
        Some(format!(
            "{signed}.{}",
            BASE64_URL_SAFE_NO_PAD.encode(signature)
        ))
    }
}

/// How Apple answered a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Accepted,
    /// The token reaches no device any more.
    Unregistered,
    Failed,
}

/// The body of a refused notification.
#[derive(Default, Deserialize)]
struct Refusal {
    reason: String,
}

/// The application and the keys that may notify it.
pub struct Application {
    /// The ten-character ID of the developer team.
    pub team_id: String,
    /// The bundle ID.
    pub topic: String,
    /// The key for builds run from Xcode.
    pub development: Option<SigningKey>,
    /// The key for `TestFlight` and the App Store.
    pub production: Option<SigningKey>,
}

impl Application {
    fn key(&self, environment: Environment) -> Option<&SigningKey> {
        match environment {
            Environment::Development => self.development.as_ref(),
            Environment::Production => self.production.as_ref(),
        }
    }
}

/// A client of the Apple Push Notification service.
pub struct Apns {
    application: Application,
    client: Client,
    /// A server in place of both of Apple's, for tests.
    server: Option<String>,
}

impl Apns {
    /// Talks to Apple's servers, or to `server` over HTTP/2 without TLS.
    pub fn new(application: Application, server: Option<String>) -> Result<Self, Error> {
        let mut client = Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none());
        if server.is_some() {
            client = client.http2_prior_knowledge();
        }
        Ok(Self {
            application,
            client: client.build()?,
            server,
        })
    }

    /// Whether there is a key for `environment`.
    pub(crate) fn serves(&self, environment: Environment) -> bool {
        self.application.key(environment).is_some()
    }

    /// Asks Apple to show the fixed notification on `device`.
    pub(crate) async fn notify(&self, device: &Device, now: u64) -> Outcome {
        let Some(key) = self.application.key(device.environment) else {
            return Outcome::Unregistered;
        };
        let Some(provider) = key.provider_token(&self.application.team_id, now) else {
            tracing::error!("a provider token could not be signed");
            return Outcome::Failed;
        };
        let server = match (&self.server, device.environment) {
            (Some(server), _) => server.as_str(),
            (None, Environment::Development) => "https://api.sandbox.push.apple.com",
            (None, Environment::Production) => "https://api.push.apple.com",
        };
        let token = crate::handle::token_text(&device.token);
        let sent = self
            .client
            .post(format!("{server}/3/device/{token}"))
            .bearer_auth(provider)
            .header("apns-topic", &self.application.topic)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .header("apns-expiration", now + EXPIRY_SECS)
            // A later notification replaces an earlier one on the device.
            .header("apns-collapse-id", "new-message")
            .json(&json!({
                "aps": {
                    "alert": { "title": "AiRC", "body": "New message" },
                    "sound": "default",
                }
            }))
            .send()
            .await;
        let response = match sent {
            Ok(response) => response,
            Err(error) => {
                // The URL holds the device token.
                tracing::warn!(error = %error.without_url(), "Apple did not answer");
                return Outcome::Failed;
            }
        };
        let status = response.status();
        if status.is_success() {
            return Outcome::Accepted;
        }
        let reason = response.json::<Refusal>().await.unwrap_or_default().reason;
        // `BadDeviceToken` also covers a token of the other environment.
        if status == StatusCode::GONE
            || matches!(reason.as_str(), "BadDeviceToken" | "DeviceTokenNotForTopic")
        {
            tracing::info!(%status, reason, "a device token was refused");
            return Outcome::Unregistered;
        }
        tracing::warn!(%status, reason, "Apple refused a notification");
        Outcome::Failed
    }
}
