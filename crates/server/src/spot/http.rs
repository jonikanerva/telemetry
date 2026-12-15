use super::{Failure, Query};
use reqwest::{
    StatusCode,
    header::{AUTHORIZATION, HeaderValue},
};
use rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs};
use std::{fmt, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

const ORIGIN: &str = "https://spot.calmdonut.com/api/v1/price/";
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct Client {
    https: reqwest::Client,
    bearer: HeaderValue,
    slots: Semaphore,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

impl Client {
    pub(super) fn new(key: &str) -> Option<Self> {
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let mut bearer = HeaderValue::from_str(&format!("Bearer {key}")).ok()?;
        bearer.set_sensitive(true);
        // Share SQLx's provider and trust roots. The runtime image has no
        // operating-system CA bundle.
        let tls = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(RootCertStore::from_iter(
                webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
            ))
            .with_no_client_auth();
        let https = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .user_agent("telemetry-web/1")
            .timeout(Duration::from_secs(3))
            .build()
            .ok()?;
        Some(Self {
            https,
            bearer,
            slots: Semaphore::new(2),
        })
    }

    pub(super) fn request(&self, query: Query) -> Result<reqwest::Request, Failure> {
        let path = match query {
            Query::History(from, to) => format!("history?from={from}&to={to}"),
            Query::Cheapest(minutes, end) => format!("cheapest?duration={minutes}&endTime={end}"),
            Query::All => "all".to_owned(),
        };
        self.https
            .get(format!("{ORIGIN}{path}"))
            .header(AUTHORIZATION, self.bearer.clone())
            .build()
            .map_err(|_| Failure::Unavailable)
    }

    pub(super) async fn fetch(&self, query: Query) -> Result<Vec<u8>, Failure> {
        let _slot = self.slots.try_acquire().map_err(|_| Failure::Unavailable)?;
        let response = self
            .https
            .execute(self.request(query)?)
            .await
            .map_err(|_| Failure::Unavailable)?;
        read(response, query).await
    }
}

pub(super) async fn read(
    mut response: reqwest::Response,
    query: Query,
) -> Result<Vec<u8>, Failure> {
    match response.status() {
        StatusCode::OK => (),
        StatusCode::NOT_FOUND if matches!(query, Query::Cheapest(_, _)) => {
            return Err(Failure::Insufficient);
        }
        _ => return Err(Failure::Unavailable),
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unavailable)? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return Err(Failure::Unavailable);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
