use super::{recovery::Page, CustomerIdentity, RecoveryTarget};
use crate::{Client, Error};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bech32::FromBase32;
use rand_core::{OsRng, RngCore};
use reqwest::Method;
use serde_json::{json, Value};
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey};
use std::{
    collections::HashSet,
    time::{SystemTime, UNIX_EPOCH},
};

impl Client {
    /// Rotate to an already durably stored identity. Reuse **the same two
    /// identities** on interruption; active-key status selects start or resume.
    /// Only encrypted replacement wraps are posted to Boat.
    pub async fn rotate_customer_key(
        &self,
        old: &CustomerIdentity,
        new: &CustomerIdentity,
    ) -> Result<usize, Error> {
        let api = self.first_party_api();
        let status: Value = api.get_json(&["account", "key"], &()).await?;
        if status["enabled"] != true || old.recipient() == new.recipient() {
            return Err(Error::KeyMismatch);
        }
        if status["key"]["publicKey"] == old.recipient() {
            let activated = api
                .register_identity(new, &["account", "key", "rotation"])
                .await?;
            if activated["key"]["publicKey"] != new.recipient() {
                return Err(Error::KeyMismatch);
            }
        } else if status["key"]["publicKey"] != new.recipient() {
            return Err(Error::KeyMismatch);
        }
        let count = api
            .move_remaining(old, &RecoveryTarget::Current(new))
            .await?;
        api.transfer_owners(old, Some(new)).await?;
        Ok(count)
    }

    /// Explicitly release data keys back to Boat and transfer running sandboxes
    /// to Boat's owner before disabling the account key. Never uses key grants.
    /// Clear caller-managed pins only after this call succeeds.
    pub async fn disable_customer_key(&self, identity: &CustomerIdentity) -> Result<usize, Error> {
        let api = self.first_party_api();
        api.pin_customer_key(identity).await?;
        let count = api
            .move_remaining(identity, &RecoveryTarget::BoatManaged)
            .await?;
        api.transfer_owners(identity, None).await?;
        let status: Value = Self::send(api.request(Method::DELETE, &["account", "key"])?).await?;
        if status["enabled"] != false {
            return Err(Error::Decode);
        }
        Ok(count)
    }
    async fn move_remaining(
        &self,
        old: &CustomerIdentity,
        target: &RecoveryTarget<'_>,
    ) -> Result<usize, Error> {
        let (route, expected): (&[&str], String) = match target {
            RecoveryTarget::Current(new) => {
                (&["account", "key", "rotation", "wraps"], new.recipient())
            }
            RecoveryTarget::BoatManaged => (&["account", "key", "held-wraps"], old.recipient()),
        };
        let mut processed = HashSet::new();
        loop {
            let status: Value = self.get_json(&["account", "key"], &()).await?;
            if status["enabled"] != true || status["key"]["publicKey"] != expected {
                return Err(Error::KeyMismatch);
            }
            let page: Page = self.get_json(route, &[("limit", "200")]).await?;
            if self
                .move_wraps(page, old, target, None, &mut processed)
                .await?
                == 0
            {
                return Ok(processed.len());
            }
        }
    }

    async fn transfer_owners(
        &self,
        old: &CustomerIdentity,
        new: Option<&CustomerIdentity>,
    ) -> Result<(), Error> {
        let owners: Value = self
            .get_json(&["account", "key", "sandbox-owners"], &())
            .await?;
        let old = old.signing_key().map_err(|_| Error::KeyMismatch)?;
        let from = old
            .public_key()
            .to_openssh()
            .map_err(|_| Error::KeyMismatch)?;
        let to = match new {
            Some(new) => {
                self.hand_over_ledger(&old, &new.signing_key().map_err(|_| Error::KeyMismatch)?)
                    .await?;
                let (_, data, _) =
                    bech32::decode(&new.recipient()).map_err(|_| Error::KeyMismatch)?;
                let bytes = Vec::<u8>::from_base32(&data).map_err(|_| Error::KeyMismatch)?;
                json!({"kind":"customer","signPub":new.signing_key().map_err(|_|Error::KeyMismatch)?.public_key().to_openssh().map_err(|_|Error::KeyMismatch)?,"encPub":URL_SAFE_NO_PAD.encode(bytes)})
            }
            None => owners["defaultOwner"].clone(),
        };
        let sandboxes = owners["sandboxes"].as_array().ok_or(Error::Decode)?;
        for sandbox in sandboxes {
            if sandbox["ownerKind"] != "customer" {
                continue;
            }
            let signer =
                PublicKey::from_openssh(sandbox["ownerSignPub"].as_str().ok_or(Error::Decode)?)
                    .map_err(|_| Error::Decode)?;
            if signer.key_data() != old.public_key().key_data() {
                continue;
            }
            if to["kind"]
                != if new.is_some() {
                    "customer"
                } else {
                    "boat-default"
                }
                || PublicKey::from_openssh(to["signPub"].as_str().ok_or(Error::Decode)?)
                    .map_err(|_| Error::Decode)?
                    .algorithm()
                    != Algorithm::Ed25519
                || URL_SAFE_NO_PAD
                    .decode(to["encPub"].as_str().ok_or(Error::Decode)?)
                    .map_err(|_| Error::Decode)?
                    .len()
                    != 32
            {
                return Err(Error::Decode);
            }
            let mut nonce = [0; 16];
            OsRng.fill_bytes(&mut nonce);
            let rotation = json!({"v":1,"vm":sandbox["vm"].as_str().ok_or(Error::Decode)?,"from":from,"to":{"kind":to["kind"],"encPub":to["encPub"],"signPub":to["signPub"]},"issuedAt":now()?,"nonce":nonce.iter().map(|b|format!("{b:02x}")).collect::<String>()});
            let sig = signature(
                &old,
                "boat-owner-rotate",
                &super::canonical(rotation.clone()),
            )?;
            let req = self
                .request(
                    Method::POST,
                    &[
                        "sandboxes",
                        sandbox["id"].as_str().ok_or(Error::Decode)?,
                        "owner-rotation",
                    ],
                )?
                .json(&json!({"rotation":rotation,"sig":sig}));
            Self::send_response(req).await?;
        }
        Ok(())
    }
}
pub(super) fn now() -> Result<u64, Error> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Request)?
        .as_millis() as u64)
}
pub(super) fn signature(key: &PrivateKey, ns: &str, msg: &str) -> Result<String, Error> {
    key.sign(ns, HashAlg::Sha512, msg.as_bytes())
        .and_then(|s| s.to_pem(LineEnding::LF))
        .map_err(|_| Error::KeyMismatch)
}
