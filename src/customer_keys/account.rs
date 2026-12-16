use super::CustomerIdentity;
use crate::{Client, Error};
use reqwest::Method;
use serde::{Deserialize, Serialize};

/// A locally verified account key, suitable for caller-managed persistence.
/// Scope records by API root, user and organization. As in `boat key pin`,
/// the pin contains the full age recipient. Compare the full recipient on use.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyPin {
    /// Full recipient checked against the locally held private identity.
    pub recipient: String,
    /// Display fingerprint supplied by Boat; the recipient is the trust anchor.
    pub fingerprint: String,
}

impl Client {
    /// Verify a persisted full-recipient pin and fingerprint before creating
    /// an encrypted client. A mismatch requires an explicit `pin_customer_key`
    /// action; the saved record is never overwritten here.
    pub async fn with_pinned_customer_key(
        &self,
        identity: std::sync::Arc<CustomerIdentity>,
        saved: &KeyPin,
    ) -> Result<Self, Error> {
        if saved.recipient != identity.recipient() {
            return Err(Error::KeyMismatch);
        }
        let current = self.pin_customer_key(&identity).await?;
        if current.fingerprint != saved.fingerprint {
            return Err(Error::KeyMismatch);
        }
        let mut client = self.clone();
        client.customer = Some(identity);
        client.sealed_requests = Default::default();
        Ok(client)
    }
    /// Verify the registered key against an identity before explicitly trusting
    /// it. Save the returned pin atomically in the caller's per-account storage.
    /// Use an organization-scoped client only for an explicit `--org`.
    pub async fn pin_customer_key(&self, identity: &CustomerIdentity) -> Result<KeyPin, Error> {
        #[derive(Deserialize)]
        struct Status {
            enabled: bool,
            key: Option<Registered>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Registered {
            public_key: String,
            fingerprint: String,
        }
        let status: Status = self.get_json(&["account", "key"], &()).await?;
        let recipient = identity.recipient();
        let key = status
            .key
            .filter(|k| status.enabled && k.public_key == recipient && !k.fingerprint.is_empty())
            .ok_or(Error::KeyMismatch)?;
        Ok(KeyPin {
            recipient,
            fingerprint: key.fingerprint,
        })
    }

    /// Permanently forget a lost key and delete the data it locked. Supply the
    /// account or organization name typed by the user. Boat requires a first-party
    /// login session (organization owner for an organization); an API key does
    /// not suffice. This operation never deletes running sandboxes or retries.
    pub async fn forget_customer_key(&self, confirmed_name: &str) -> Result<(), Error> {
        if confirmed_name.trim().is_empty() {
            return Err(Error::Request);
        }
        let req = self
            .request(Method::DELETE, &["account", "key"])?
            .json(&serde_json::json!({"forget":true,"confirm":confirmed_name}));
        let response: serde_json::Value = Self::send(req).await?;
        if response["enabled"] != false {
            return Err(Error::Decode);
        }
        Ok(())
    }
}
