use crate::{Client, Error};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ssh_key::{PrivateKey, PublicKey, SshSig};

const PATH: &[&str] = &["account", "key", "owned-ledger"];
const NS: &str = "boat-owned-sandboxes";
#[derive(Deserialize)]
struct Entry {
    entry: String,
    sig: String,
}
#[derive(Deserialize)]
struct Ledger {
    entries: Vec<Entry>,
}

fn key(s: &Value) -> Result<PublicKey, Error> {
    PublicKey::from_openssh(s.as_str().ok_or(Error::Decode)?).map_err(|_| Error::KeyMismatch)
}
impl Client {
    pub(super) async fn hand_over_ledger(
        &self,
        old: &PrivateKey,
        new: &PrivateKey,
    ) -> Result<(), Error> {
        for _ in 0..3 {
            let ledger: Ledger = self.get_json(PATH, &()).await?;
            let mut previous = "genesis".to_owned();
            let mut owner: Option<PublicKey> = None;
            for (index, signed) in ledger.entries.iter().enumerate() {
                let e: Value = serde_json::from_str(&signed.entry).map_err(|_| Error::Decode)?;
                let signer = key(&e["signPub"])?;
                if e["v"] != 1
                    || e["seq"].as_u64() != Some(index as u64)
                    || e["prev"] != previous
                    || (e["kind"] != "restart"
                        && owner
                            .as_ref()
                            .is_some_and(|k| k.key_data() != signer.key_data()))
                {
                    return Err(Error::KeyMismatch);
                }
                let sig = SshSig::from_pem(&signed.sig).map_err(|_| Error::KeyMismatch)?;
                signer
                    .verify(NS, signed.entry.as_bytes(), &sig)
                    .map_err(|_| Error::KeyMismatch)?;
                owner = Some(match e["kind"].as_str() {
                    Some("rotate") => key(&e["to"])?,
                    Some("sandbox" | "restart") => signer,
                    _ => return Err(Error::Decode),
                });
                previous = format!("{:x}", Sha256::digest(signed.entry.as_bytes()));
            }
            let Some(owner) = owner else { return Ok(()) };
            if owner.key_data() == new.public_key().key_data() {
                return Ok(());
            }
            if owner.key_data() != old.public_key().key_data() {
                return Err(Error::KeyMismatch);
            }
            let bare = |key: &PrivateKey| {
                PublicKey::new(key.public_key().key_data().clone(), "")
                    .to_openssh()
                    .map_err(|_| Error::KeyMismatch)
            };
            let entry = super::canonical(
                json!({"v":1,"seq":ledger.entries.len(),"prev":previous,"kind":"rotate","to":bare(new)?,"signPub":bare(old)?,"at":super::rotation::now()?}),
            );
            let sig = super::rotation::signature(old, NS, &entry)?;
            let req = self
                .request(Method::POST, PATH)?
                .json(&json!({"entry":entry,"sig":sig}));
            match Self::send_response(req).await {
                Err(Error::Api { status, .. }) if status == 409 => continue,
                result => return result.map(|_| ()),
            }
        }
        Err(Error::KeyMismatch)
    }
}
