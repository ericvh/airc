//! The gateway between a client and a stand-in for Apple's server.

use std::sync::{Arc, Mutex};

use airc_push_gateway::{Apns, Application, HandleKey, SigningKey, router};
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_FIXED, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair,
    UnparsedPublicKey,
};
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Version};
use axum::routing::post;
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};

struct Notification {
    token: String,
    headers: HeaderMap,
    body: Value,
}

/// What the stand-in answers next, and what it received.
#[derive(Clone)]
struct Apple {
    answer: Arc<Mutex<(StatusCode, &'static str)>>,
    received: Arc<Mutex<Vec<Notification>>>,
}

async fn device(
    State(apple): State<Apple>,
    Path(token): Path<String>,
    version: Version,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, String) {
    assert_eq!(version, Version::HTTP_2);
    apple.received.lock().unwrap().push(Notification {
        token,
        headers,
        body: serde_json::from_str(&body).unwrap(),
    });
    let (status, reason) = *apple.answer.lock().unwrap();
    (status, json!({ "reason": reason }).to_string())
}

async fn listen(service: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, service).await });
    url
}

struct Setup {
    apple: Apple,
    url: String,
    client: reqwest::Client,
    public: Vec<u8>,
}

impl Setup {
    async fn new() -> Self {
        let apple = Apple {
            answer: Arc::new(Mutex::new((StatusCode::OK, ""))),
            received: Arc::default(),
        };
        let server = listen(
            Router::new()
                .route("/3/device/{token}", post(device))
                .with_state(apple.clone()),
        )
        .await;
        let signing = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
        let der = signing.to_pkcs8v1().unwrap();
        let p8 = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            BASE64_STANDARD.encode(der.as_ref())
        );
        let application = Application {
            team_id: "TEAM123456".into(),
            topic: "org.example.airc".into(),
            development: Some(SigningKey::new(&p8, "KEY1234567").unwrap()),
            production: None,
        };
        let apns = Apns::new(application, Some(server)).unwrap();
        Self {
            apple,
            url: listen(router(HandleKey::new(&[3; 32]), apns)).await,
            client: reqwest::Client::new(),
            public: signing.public_key().as_ref().to_vec(),
        }
    }

    async fn post(&self, path: &str, body: Value) -> reqwest::Response {
        let url = format!("{}{path}", self.url);
        self.client.post(url).json(&body).send().await.unwrap()
    }

    async fn handle(&self, token: &str) -> String {
        let body = json!({ "token": token, "environment": "development" });
        let response = self.post("/v1/register", body).await;
        assert_eq!(response.status(), 200);
        let body: Value = response.json().await.unwrap();
        body["handle"].as_str().unwrap().to_owned()
    }

    async fn push(&self, handle: &str) -> u16 {
        let response = self.post("/v1/push", json!({ "handle": handle })).await;
        response.status().as_u16()
    }

    fn received(&self) -> usize {
        self.apple.received.lock().unwrap().len()
    }

    fn answer(&self, status: StatusCode, reason: &'static str) {
        *self.apple.answer.lock().unwrap() = (status, reason);
    }
}

#[tokio::test]
async fn a_handle_becomes_one_signed_notification_with_fixed_text() {
    let setup = Setup::new().await;
    let token = "ab".repeat(32);
    let handle = setup.handle(&token).await;
    assert!(!handle.contains(&token));
    assert_eq!(setup.push(&handle).await, 204);
    // A second mailbox asks for the same device.
    let other = setup.handle(&token).await;
    assert_eq!(setup.push(&other).await, 204);

    let received = setup.apple.received.lock().unwrap();
    let [notification] = &received[..] else {
        panic!("{} notifications", received.len());
    };
    assert_eq!(notification.token, token);
    assert_eq!(
        notification.body,
        json!({"aps": {"alert": {"title": "AiRC", "body": "New message"}, "sound": "default"}})
    );
    let header = |name: &str| notification.headers[name].to_str().unwrap();
    assert_eq!(header("apns-topic"), "org.example.airc");
    assert_eq!(header("apns-push-type"), "alert");

    let provider = header("authorization").strip_prefix("Bearer ").unwrap();
    let (signed, signature) = provider.rsplit_once('.').unwrap();
    let decode = |part: &str| BASE64_URL_SAFE_NO_PAD.decode(part).unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &setup.public)
        .verify(signed.as_bytes(), &decode(signature))
        .unwrap();
    let (head, claims) = signed.split_once('.').unwrap();
    let json = |part: &str| serde_json::from_slice::<Value>(&decode(part)).unwrap();
    assert_eq!(json(head), json!({"alg": "ES256", "kid": "KEY1234567"}));
    assert_eq!(json(claims)["iss"], "TEAM123456");
}

#[tokio::test]
async fn a_mailbox_learns_whether_to_retry_or_forget_a_handle() {
    let setup = Setup::new().await;
    let handle = setup.handle(&"cd".repeat(32)).await;
    setup.answer(StatusCode::SERVICE_UNAVAILABLE, "ServiceUnavailable");
    assert_eq!(setup.push(&handle).await, 502);
    setup.answer(StatusCode::GONE, "Unregistered");
    assert_eq!(setup.push(&handle).await, 410, "a failure can be retried");
    let other = setup.handle(&"ef".repeat(32)).await;
    setup.answer(StatusCode::BAD_REQUEST, "BadDeviceToken");
    assert_eq!(setup.push(&other).await, 410);
    assert_eq!(setup.received(), 3);
    assert_eq!(setup.push("forged").await, 410);
    assert_eq!(
        setup.received(),
        3,
        "Apple is not asked about a forged handle"
    );
}

#[tokio::test]
async fn a_registration_the_gateway_cannot_serve_is_refused() {
    let setup = Setup::new().await;
    let body = json!({ "token": "ab".repeat(32), "environment": "production" });
    let status = setup.post("/v1/register", body).await.status();
    assert_eq!(status, 404, "it has no key for production");
    for body in [
        json!({ "token": "../../secret", "environment": "development" }),
        json!({ "token": "ab".repeat(32), "environment": "elsewhere" }),
        json!({ "token": "ab".repeat(4000), "environment": "development" }),
    ] {
        let status = setup.post("/v1/register", body).await.status();
        assert!(status.is_client_error(), "{status}");
    }
}
