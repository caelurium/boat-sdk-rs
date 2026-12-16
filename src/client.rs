use reqwest::{RequestBuilder, Response, Url};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

use crate::{Config, Error};

pub(crate) fn transport() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(30))
}

/// Reusable asynchronous Boat API client. Clones share the connection pool.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    pub(crate) headers: reqwest::header::HeaderMap,
    pub(crate) customer: Option<std::sync::Arc<crate::customer_keys::CustomerIdentity>>,
    pub(crate) sealed_requests: std::sync::Arc<crate::customer_keys::provision::SealedRequests>,
}

impl Client {
    pub(crate) fn first_party_api(&self) -> Self {
        let mut client = self.clone();
        client.base.set_path("/api/boat");
        client.customer = None;
        client
    }
    /// Connect to the hosted API using a Boat API key.
    pub fn new(api_key: &str) -> Result<Self, Error> {
        Self::from_config(Config::new(api_key)?)
    }

    /// Call the hosted API with an existing Boat OAuth access token.
    /// Permissions follow the grant. Construct a new client after refreshing.
    pub fn from_access_token(access_token: &str) -> Result<Self, Error> {
        Self::from_config(Config::from_access_token(access_token)?)
    }

    /// Build a client for the configured root and organization.
    pub fn from_config(config: Config) -> Result<Self, Error> {
        let http = transport().build().map_err(|_| Error::Configuration)?;
        Ok(Self {
            http,
            base: config.base,
            headers: config.headers,
            customer: config.customer,
            sealed_requests: Default::default(),
        })
    }

    fn endpoint(&self, path: &[&str]) -> Result<Url, Error> {
        let mut url = self.base.clone();
        if path.is_empty() || path.iter().any(|s| matches!(*s, "" | "." | "..")) {
            return Err(Error::Request);
        }
        url.path_segments_mut()
            .map_err(|_| Error::Request)?
            .pop_if_empty()
            .extend(path);
        Ok(url)
    }

    pub(crate) fn request(
        &self,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<RequestBuilder, Error> {
        if self.customer.is_some() {
            crate::customer_keys::transport::guard(&method, path)?;
        }
        self.wire_request(method, path)
    }
    pub(crate) fn wire_request(
        &self,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<RequestBuilder, Error> {
        Ok(self
            .http
            .request(method, self.endpoint(path)?)
            .headers(self.headers.clone()))
    }

    pub(crate) fn origin_request(
        &self,
        method: reqwest::Method,
        path: &[&str],
    ) -> Result<RequestBuilder, Error> {
        if path.iter().any(|s| matches!(*s, "" | "." | "..")) {
            return Err(Error::Request);
        }
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Request)?
            .clear()
            .extend(path);
        Ok(self.http.request(method, url).headers(self.headers.clone()))
    }

    /// GET a JSON endpoint with path segments relative to the API root and
    /// URL-encoded query parameters. Pass `&()` for an empty query.
    /// Buffered JSON responses are limited to 16 MiB.
    pub async fn get_json<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        path: &[&str],
        query: &Q,
    ) -> Result<T, Error> {
        self.send_api(self.request(reqwest::Method::GET, path)?.query(query))
            .await
    }

    /// POST a serializable JSON body and decode the JSON response (up to 16 MiB).
    pub async fn post_json<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &[&str],
        body: &B,
    ) -> Result<T, Error> {
        self.send_api(self.request(reqwest::Method::POST, path)?.json(body))
            .await
    }

    pub(crate) async fn send<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Error> {
        Self::decode(Self::send_response(request).await?).await
    }

    pub(crate) async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, Error> {
        let body = read_body(response, 16 * 1024 * 1024).await?;
        serde_json::from_slice(&body).map_err(|_| Error::Decode)
    }

    pub(crate) async fn send_response(request: RequestBuilder) -> Result<Response, Error> {
        Self::checked_response(request, false).await
    }

    pub(crate) async fn checked_response(
        request: RequestBuilder,
        allow_not_modified: bool,
    ) -> Result<Response, Error> {
        let response = request.send().await.map_err(|e| {
            if e.is_builder() {
                Error::Request
            } else {
                Error::Transport
            }
        })?;
        Self::check_status(response, allow_not_modified).await
    }
    pub(crate) async fn check_status(
        response: Response,
        allow_not_modified: bool,
    ) -> Result<Response, Error> {
        let status = response.status();
        if allow_not_modified && status == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(response);
        }
        if !status.is_success() {
            let header_id = response
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let envelope: Envelope = match read_body(response, 64 * 1024).await {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
                Err(_) => Envelope::default(),
            };
            return Err(Error::Api {
                status,
                code: envelope
                    .code
                    .or_else(|| envelope.error.and_then(|e| e.code)),
                request_id: envelope.request_id.or(header_id),
            });
        }
        Ok(response)
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").finish_non_exhaustive()
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    code: Option<String>,
    error: Option<Detail>,
    request_id: Option<String>,
}

#[derive(Deserialize)]
struct Detail {
    code: Option<String>,
}

pub(crate) async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Transport)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
