use super::CustomerIdentity;
use crate::{client::read_body, Client, Error};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use reqwest::{header::HeaderValue, Method, RequestBuilder, Response};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use zeroize::Zeroizing;

pub(crate) fn guard(method: &Method, path: &[&str]) -> Result<(), Error> {
    let machine = matches!(
        path,
        [
            "sandboxes",
            _,
            "commands"
                | "processes"
                | "files"
                | "prompt"
                | "steer"
                | "interrupt"
                | "desktop"
                | "browser"
                | "host"
                | "sshkey"
                | "ssh-private-key"
                | "artifacts",
            ..
        ]
    );
    let secret_write = method != Method::GET
        && matches!(
            path,
            [
                "secrets" | "environments" | "repos" | "credential-profiles",
                ..
            ] | ["sandboxes"]
                | ["sandboxes", _, "resume" | "fork"]
        );
    if machine || secret_write {
        return Err(Error::RequiresSealedRoute);
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wrap {
    id: String,
    wrapped: String,
    #[serde(default)]
    local_only: bool,
}
#[derive(Deserialize)]
struct Challenge {
    code: String,
    wraps: Vec<Wrap>,
}
#[derive(Serialize)]
struct Grant {
    keys: BTreeMap<String, crate::SecretString>,
}
fn grant(identity: &CustomerIdentity, wraps: Vec<Wrap>) -> Result<Grant, Error> {
    let mut seen = HashSet::new();
    let mut keys = BTreeMap::new();
    if wraps.len() > 500 {
        return Err(Error::Decode);
    }
    for wrap in wraps {
        if !seen.insert(wrap.id.clone()) {
            return Err(Error::Decode);
        }
        if wrap.local_only {
            continue;
        }
        let key = identity
            .unwrap(&wrap.wrapped)
            .map_err(|_| Error::KeyMismatch)?;
        keys.insert(wrap.id, crate::SecretString::new(STANDARD.encode(&key[..])));
    }
    if keys.is_empty() {
        return Err(Error::RequiresSealedRoute);
    }
    Ok(Grant { keys })
}
impl Client {
    pub(crate) async fn send_api<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, Error> {
        let response = self.api_response(request, false).await?;
        self.decode_api(response).await
    }
    pub(crate) async fn decode_api<T: DeserializeOwned>(
        &self,
        response: Response,
    ) -> Result<T, Error> {
        let Some(key) = &self.customer else {
            return Self::decode(response).await;
        };
        let bytes = read_body(response, 16 * 1024 * 1024).await?;
        if !bytes
            .windows(b"\"customerKeyWraps\"".len())
            .any(|w| w == b"\"customerKeyWraps\"")
        {
            return serde_json::from_slice(&bytes).map_err(|_| Error::Decode);
        }
        let value = serde_json::from_slice(&bytes).map_err(|_| Error::Decode)?;
        let opened = key.open_response(value).map_err(|_| Error::KeyMismatch)?;
        serde_json::from_value(opened).map_err(|_| Error::Decode)
    }
    pub(crate) async fn api_response(
        &self,
        request: RequestBuilder,
        allow_not_modified: bool,
    ) -> Result<Response, Error> {
        let Some(identity) = &self.customer else {
            return Self::checked_response(request, allow_not_modified).await;
        };
        let (http, built) = request.build_split();
        let mut req = built.map_err(|_| Error::Request)?;
        let first = req.try_clone().ok_or(Error::Request)?;
        let response = http.execute(first).await.map_err(|_| Error::Transport)?;
        if response.status() != 428 {
            return Self::check_status(response, allow_not_modified).await;
        }
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = read_body(response, 1024 * 1024).await?;
        let challenge = serde_json::from_slice::<Challenge>(&bytes)
            .ok()
            .filter(|c| c.code == "key_required")
            .ok_or(Error::Api {
                status,
                code: None,
                request_id,
            })?;
        let grant = grant(identity, challenge.wraps)?;
        match *req.method() {
            Method::GET | Method::DELETE => {
                let bytes = Zeroizing::new(serde_json::to_vec(&grant).map_err(|_| Error::Request)?);
                let encoded = Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_slice()));
                let mut header = HeaderValue::from_str(&encoded).map_err(|_| Error::Request)?;
                header.set_sensitive(true);
                req.headers_mut().insert("boat-key-grant", header);
            }
            Method::POST | Method::PUT | Method::PATCH => {
                let mut body: Value = match req.body() {
                    None => serde_json::json!({}),
                    Some(b) => serde_json::from_slice(b.as_bytes().ok_or(Error::Request)?)
                        .map_err(|_| Error::Request)?,
                };
                body.as_object_mut().ok_or(Error::Request)?.insert(
                    "keyGrant".into(),
                    serde_json::to_value(&grant).map_err(|_| Error::Request)?,
                );
                *req.body_mut() = Some(
                    serde_json::to_vec(&body)
                        .map_err(|_| Error::Request)?
                        .into(),
                );
                req.headers_mut()
                    .insert("content-type", HeaderValue::from_static("application/json"));
                req.headers_mut().remove("content-length");
            }
            _ => return Err(Error::Request),
        }
        Self::check_status(
            http.execute(req).await.map_err(|_| Error::Transport)?,
            allow_not_modified,
        )
        .await
    }
}
