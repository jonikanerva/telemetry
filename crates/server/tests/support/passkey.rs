//! A fresh test key for the in-memory and PostgreSQL router tests.
//! Only the public record enters the fixture store. Logins use the real
//! challenge, signature verification, cookie, and session paths.
use std::sync::LazyLock;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use passki::{Passki, StoredPasskey};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tower::ServiceExt;

pub const ORIGIN: &str = "https://telemetry.test";
const ID: &[u8] = b"test credential";
const OWNER: &[u8] = b"test owner";
static SIGNER: LazyLock<Ed25519KeyPair> = LazyLock::new(|| Ed25519KeyPair::generate().unwrap());

pub fn record() -> Value {
    // COSE OKP, EdDSA, Ed25519, 32-byte public key (RFC 9053 section 7.3).
    let mut public = vec![0xa4, 1, 1, 3, 0x27, 0x20, 6, 0x21, 0x58, 32];
    public.extend_from_slice(SIGNER.public_key().as_ref());
    let mut key = StoredPasskey::default();
    key.algorithm = -8;
    key.public_key = public;
    key.credential_id = ID.to_vec();
    json!({"id":"fixture", "name":"Test key", "owner":OWNER, "passkey":key})
}

fn assertion(challenge: &Value) -> Value {
    let options: Value = serde_json::from_str(challenge["options"].as_str().unwrap()).unwrap();
    let client = json!({
        "type":"webauthn.get", "challenge":options["challenge"], "origin":ORIGIN,
    })
    .to_string();
    let mut data = Sha256::digest(b"telemetry.test").to_vec();
    data.extend_from_slice(&[0x05, 0, 0, 0, 0]); // Present, verified, no counter.
    let mut signed = data.clone();
    signed.extend_from_slice(&Sha256::digest(client.as_bytes()));
    let credential = json!({
        "rawId":Passki::base64_encode(ID),
        "response":{
            "clientDataJSON":Passki::base64_encode(client.as_bytes()),
            "authenticatorData":Passki::base64_encode(&data),
            "signature":Passki::base64_encode(SIGNER.sign(&signed).as_ref()),
            "userHandle":Passki::base64_encode(OWNER)
        }
    });
    json!({"ticket":challenge["ticket"],"credential":credential.to_string()})
}

pub async fn login(app: &Router, presented: &str) -> Response {
    let post = |path: &str, body: Value| {
        let request = Request::post(path)
            .header(header::ORIGIN, ORIGIN)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, presented)
            .body(Body::from(body.to_string()))
            .unwrap();
        app.clone().oneshot(request)
    };
    let start = post("/api/v1/passkey/start", json!({})).await.unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let bytes = to_bytes(start.into_body(), 16 * 1024).await.unwrap();
    let challenge = serde_json::from_slice(&bytes).unwrap();
    let finish = post("/api/v1/passkey/finish", assertion(&challenge))
        .await
        .unwrap();
    assert_eq!(finish.status(), StatusCode::OK);
    finish
}

pub async fn login_cookie(app: &Router, presented: &str) -> String {
    let response = login(app, presented).await;
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}
