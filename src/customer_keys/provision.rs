use super::{content::ContentKey, CustomerIdentity};
use crate::{Client, Error};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

#[derive(Default)]
pub(crate) struct SealedRequests(Mutex<HashMap<String, Cached>>);
struct Cached {
    digest: [u8; 32],
    wire: Value,
    at: Instant,
}

impl Client {
    fn key_status_client(&self) -> Self {
        let mut api = self.first_party_api();
        api.headers.remove("x-boat-org");
        api
    }
    async fn verify_recipient(
        &self,
        identity: &CustomerIdentity,
        query: &[(&str, &str)],
    ) -> Result<bool, Error> {
        let status: Value = self.get_json(&["account", "key"], query).await?;
        match (status["enabled"].as_bool(), status["key"].as_object()) {
            (Some(true), Some(key))
                if key.get("publicKey").and_then(Value::as_str) == Some(&identity.recipient()) =>
            {
                Ok(true)
            }
            (Some(false), None) => Ok(false),
            _ => Err(Error::KeyMismatch),
        }
    }
    async fn prepare_box(
        &self,
        identity: &CustomerIdentity,
        path: &[&str],
        mut body: Value,
    ) -> Result<Value, Error> {
        let api = self.key_status_client();
        let mut scope = Vec::new();
        if path == ["sandboxes"] {
            let org = body["org"]
                .as_str()
                .or(body["teamId"].as_str())
                .or_else(|| self.headers.get("x-boat-org").and_then(|v| v.to_str().ok()));
            if let Some(org) = org {
                scope.push(("org", org.to_owned()));
            }
            scope.push(("for", "create".into()));
        } else {
            let info: Value = api
                .get_json(&["sandboxes", path[1]], &[("include", "keyLocked")])
                .await?;
            let sandbox = info
                .get("sandbox")
                .or_else(|| info.get("box"))
                .unwrap_or(&info);
            if let Some(team) = sandbox["team"]["id"].as_str().filter(|s| *s != "personal") {
                if api.verify_recipient(identity, &[("org", team)]).await? {
                    scope.push(("org", team.to_owned()));
                }
            }
            if scope.is_empty()
                && path[2] == "resume"
                && sandbox["access"].as_str().is_some_and(|s| s != "owner")
            {
                return Err(Error::KeyMismatch);
            }
        }
        let query: Vec<_> = scope.iter().map(|(k, v)| (*k, v.as_str())).collect();
        if !api.verify_recipient(identity, &query).await? {
            return Err(Error::KeyMismatch);
        }
        let mut key = None;
        for field in ["setupScript", "env", "files"] {
            let Some(value) = body.get_mut(field) else {
                continue;
            };
            if key.is_none() {
                key = Some(ContentKey::register(&api, identity, &query).await?);
            }
            let seal = key.as_ref().ok_or(Error::KeyMismatch)?;
            *value = if field == "setupScript" {
                json!(seal.seal(value.as_str().ok_or(Error::Request)?.as_bytes())?)
            } else {
                let bytes = Zeroizing::new(serde_json::to_vec(value).map_err(|_| Error::Request)?);
                json!({"$sealedJson":seal.seal(&bytes)?})
            };
        }
        Ok(body)
    }
    async fn cached_box(
        &self,
        identity: &CustomerIdentity,
        path: &[&str],
        body: Value,
        key: &str,
    ) -> Result<Value, Error> {
        let digest = Sha256::digest(&*Zeroizing::new(
            serde_json::to_vec(&(path, &body)).map_err(|_| Error::Request)?,
        ))
        .into();
        let mut cache = self.sealed_requests.0.lock().await;
        cache.retain(|_, r| r.at.elapsed() < Duration::from_secs(3600));
        if let Some(r) = cache.get_mut(key) {
            if r.digest != digest {
                return Err(Error::Request);
            }
            r.at = Instant::now();
            return Ok(r.wire.clone());
        }
        if cache.len() >= 1024 {
            return Err(Error::Request);
        }
        let wire = self.prepare_box(identity, path, body).await?;
        cache.insert(
            key.into(),
            Cached {
                digest,
                wire: wire.clone(),
                at: Instant::now(),
            },
        );
        Ok(wire)
    }
    pub(crate) async fn provision_sealed<T: DeserializeOwned>(
        &self,
        identity: &CustomerIdentity,
        path: &[&str],
        body: Value,
        key: Option<&str>,
    ) -> Result<T, Error> {
        let wire = match key {
            Some(k) => self.cached_box(identity, path, body, k).await?,
            None => self.prepare_box(identity, path, body).await?,
        };
        let mut req = self.wire_request(Method::POST, path)?.json(&wire);
        if let Some(k) = key {
            req = req.header("Idempotency-Key", k);
        }
        let answer: Value = self.send_api(req).await?;
        let ids: Vec<&str> = match answer["sandboxes"].as_array().filter(|a| !a.is_empty()) {
            Some(batch) => batch
                .iter()
                .map(|s| s["id"].as_str().ok_or(Error::Decode))
                .collect::<Result<_, _>>()?,
            None => vec![answer["sandbox"]["id"]
                .as_str()
                .or(answer["id"].as_str())
                .ok_or(Error::Decode)?],
        };
        for (i, id) in ids.iter().enumerate() {
            if self
                .send_customer_keys(id, identity, Duration::from_secs(600))
                .await
                .is_err()
            {
                return Err(Error::DeliveryPending {
                    sandbox_ids: ids[i..].iter().map(|s| s.to_string()).collect(),
                });
            }
        }
        serde_json::from_value(answer).map_err(|_| Error::Decode)
    }

    pub(crate) async fn send_environment<T: DeserializeOwned, B: serde::Serialize>(
        &self,
        method: Method,
        path: &[&str],
        body: &B,
    ) -> Result<T, Error> {
        let Some(identity) = &self.customer else {
            return self.send_api(self.request(method, path)?.json(body)).await;
        };
        let api = self.key_status_client();
        let mut query: Vec<_> = path
            .get(1)
            .map(|id| ("environment", *id))
            .into_iter()
            .collect();
        if let Some(org) = self.headers.get("x-boat-org") {
            query.push(("org", org.to_str().map_err(|_| Error::Configuration)?));
        }
        if !api.verify_recipient(identity, &query).await? {
            return Err(Error::KeyMismatch);
        }
        let mut body = serde_json::to_value(body).map_err(|_| Error::Request)?;
        if body["repositories"].as_array().is_some_and(|repos| {
            repos
                .iter()
                .any(|r| r["setupScript"].as_str().is_some_and(|s| !s.is_empty()))
        }) {
            return Err(Error::RequiresSealedRoute);
        }
        if body.get("envContents").is_some() || body.get("secretFiles").is_some() {
            let key = ContentKey::register(&api, identity, &query).await?;
            if let Some(v) = body.get_mut("envContents") {
                *v = json!(key.seal(v.as_str().ok_or(Error::Request)?.as_bytes())?);
            }
            if let Some(v) = body.get_mut("secretFiles") {
                let bytes = Zeroizing::new(serde_json::to_vec(v).map_err(|_| Error::Request)?);
                *v = json!(key.seal(&bytes)?);
            }
        }
        self.send_api(self.wire_request(method, path)?.json(&body))
            .await
    }
}
