use super::CustomerIdentity;
use crate::{Client, Error};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::Method;
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use zeroize::Zeroizing;

/// Explicit destination for keys still held by a retired identity.
pub enum RecoveryTarget<'a> {
    /// Rewrap locally. The registered recipient must match this identity.
    Current(&'a CustomerIdentity),
    /// Give data keys back to Boat. Refused if any customer key is active.
    BoatManaged,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    enabled: bool,
    key: Option<Registered>,
    #[serde(default)]
    old_keys: Vec<Registered>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Registered {
    id: String,
    public_key: String,
}
#[derive(Deserialize)]
pub(super) struct Page {
    wraps: Vec<Wrap>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wrap {
    id: String,
    wrapped: String,
    key_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", untagged)]
enum Item {
    Rewrap {
        id: String,
        wrapped: String,
        #[serde(rename = "keyCheck")]
        key_check: String,
    },
    Release {
        id: String,
        #[serde(rename = "dataKey", serialize_with = "serialize_secret")]
        data_key: Zeroizing<String>,
    },
}
fn serialize_secret<S: serde::Serializer>(
    key: &Zeroizing<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(key.as_str())
}

impl Client {
    /// Recover data still held by an old identity, using the first-party
    /// key routes on the same origin as this client.
    /// The server tracks completed batches; rerun after interruption. Returns
    /// the number moved in this invocation. Never replays a failed write.
    pub async fn recover_customer_key(
        &self,
        old: &CustomerIdentity,
        target: RecoveryTarget<'_>,
    ) -> Result<usize, Error> {
        let mut moved = 0;
        let api = self.first_party_api();
        let mut previous = HashSet::new();
        let recipient = old.recipient();
        loop {
            let status: Status = api.get_json(&["account", "key"], &()).await?;
            match (&target, status.enabled, status.key) {
                (RecoveryTarget::BoatManaged, false, None) => {}
                (RecoveryTarget::Current(identity), true, Some(k))
                    if identity.recipient() == k.public_key && k.public_key != recipient => {}
                _ => return Err(Error::KeyMismatch),
            }
            let Some(source) = status.old_keys.iter().find(|k| k.public_key == recipient) else {
                return if moved > 0 {
                    Ok(moved)
                } else {
                    Err(Error::KeyMismatch)
                };
            };
            let page: Page = api
                .get_json(
                    &["account", "key", "held-wraps"],
                    &[("keyId", source.id.as_str()), ("limit", "200")],
                )
                .await?;
            let count = api
                .move_wraps(page, old, &target, Some(&source.id), &mut previous)
                .await?;
            if count == 0 {
                return Ok(moved);
            }
            moved += count;
        }
    }

    pub(super) async fn move_wraps(
        &self,
        page: Page,
        old: &CustomerIdentity,
        target: &RecoveryTarget<'_>,
        source: Option<&str>,
        previous: &mut HashSet<String>,
    ) -> Result<usize, Error> {
        if page.wraps.is_empty() {
            return Ok(0);
        }
        if page.wraps.len() > 200 {
            return Err(Error::Decode);
        }
        let mut ids = HashSet::new();
        let mut items = Vec::with_capacity(page.wraps.len());
        for wrap in page.wraps {
            if source.is_some_and(|id| wrap.key_id != id)
                || previous.contains(&wrap.id)
                || !ids.insert(wrap.id.clone())
            {
                return Err(Error::Decode);
            }
            let key = old.unwrap(&wrap.wrapped).map_err(|_| Error::KeyMismatch)?;
            items.push(match target {
                RecoveryTarget::Current(identity) => {
                    let ciphertext = age::encrypt(&identity.0.to_public(), &key[..])
                        .map_err(|_| Error::KeyMismatch)?;
                    let wrapped = STANDARD.encode(ciphertext);
                    if *identity.unwrap(&wrapped).map_err(|_| Error::KeyMismatch)? != *key {
                        return Err(Error::KeyMismatch);
                    }
                    let check = hmac::sign(
                        &hmac::Key::new(hmac::HMAC_SHA256, &key[..]),
                        format!("boat-key-check:{}", wrap.id).as_bytes(),
                    );
                    Item::Rewrap {
                        id: wrap.id,
                        wrapped,
                        key_check: check.as_ref()[..16]
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect(),
                    }
                }
                RecoveryTarget::BoatManaged => Item::Release {
                    id: wrap.id,
                    data_key: Zeroizing::new(STANDARD.encode(&key[..])),
                },
            });
        }
        #[derive(Serialize)]
        struct Batch {
            items: Vec<Item>,
        }
        let path: &[&str] = match target {
            RecoveryTarget::Current(_) => &["account", "key", "rotation", "wraps"],
            RecoveryTarget::BoatManaged => &["account", "key", "release"],
        };
        let size = items.len();
        Self::send_response(self.request(Method::POST, path)?.json(&Batch { items })).await?;
        previous.extend(ids);
        Ok(size)
    }
}
