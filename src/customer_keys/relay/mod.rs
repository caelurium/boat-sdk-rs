mod push;
mod seal;
pub use push::CustomerAiCredentials;
pub use push::CustomerEnvironment;
pub use push::CustomerSecretFile;
#[cfg(test)]
mod tests;
mod trust;

use super::CustomerIdentity;
use crate::{Client, Error, SecretString};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
    Engine,
};
use rand_core::{OsRng, RngCore};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey, PublicKey};
use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use trust::VerifiedVm;
use x25519_dalek::{PublicKey as XPublic, StaticSecret};
use zeroize::Zeroizing;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn nonce() -> String {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    hex(&bytes)
}
fn sign(key: &PrivateKey, ns: &str, text: &str) -> Result<String, Error> {
    key.sign(ns, HashAlg::Sha512, text.as_bytes())
        .and_then(|s| s.to_pem(LineEnding::LF))
        .map_err(|_| Error::KeyMismatch)
}

struct RelayRequest {
    auth: String,
    sealed: String,
    reply: StaticSecret,
    nonce: String,
}
impl RelayRequest {
    fn new(
        vm: &VerifiedVm,
        owner: &CustomerIdentity,
        route: &str,
        payload: &impl Serialize,
    ) -> Result<Self, Error> {
        let issued = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Request)?;
        let session = PrivateKey::new(Ed25519Keypair::random(&mut OsRng).into(), "boat-session")
            .map_err(|_| Error::KeyMismatch)?;
        let from = issued.as_secs().saturating_sub(30);
        let cert = json!({"v":1,"vm":vm.name,"sessionPub":session.public_key().to_openssh().map_err(|_|Error::KeyMismatch)?,"notBefore":from,"notAfter":from+300,"scopes":[route],"certNonce":nonce()});
        let cert_sig = sign(
            &owner.signing_key().map_err(|_| Error::KeyMismatch)?,
            "boat-owner-cert",
            &super::canonical(cert.clone()),
        )?;
        let nonce = nonce();
        let plain = Zeroizing::new(serde_json::to_vec(payload).map_err(|_| Error::Request)?);
        let sealed = seal::seal(
            vm.encryption,
            &plain,
            &format!("{}\n{route}\n{nonce}", vm.name),
        )?;
        let reply = StaticSecret::random_from_rng(OsRng);
        let head = super::canonical(
            json!({"cert":{"cert":cert,"certSig":cert_sig},"vm":vm.name,"route":route,"issuedAt":issued.as_millis() as u64,"nonce":nonce,"bodySha256":hex(&Sha256::digest(sealed.as_bytes())),"replyPub":B64.encode(XPublic::from(&reply).as_bytes())}),
        );
        let auth = format!(
            "v1.{}.{}",
            B64.encode(&head),
            B64.encode(sign(&session, "boat-owner-req", &head)?)
        );
        Ok(Self {
            auth,
            sealed,
            reply,
            nonce,
        })
    }
    fn open(&self, vm: &VerifiedVm, wire: &str) -> Result<Value, Error> {
        let (sig, sealed) = wire
            .strip_prefix("r1.")
            .and_then(|s| s.split_once('.'))
            .ok_or(Error::KeyMismatch)?;
        let sig = B64.decode(sig).map_err(|_| Error::KeyMismatch)?;
        trust::verify(
            &vm.signing,
            "boat-vm-reply",
            &format!("{}\n{sealed}", self.nonce),
            std::str::from_utf8(&sig).map_err(|_| Error::KeyMismatch)?,
        )?;
        let bytes = seal::open(&self.reply, sealed, &format!("{}\n{}", vm.name, self.nonce))?;
        serde_json::from_slice(&bytes).map_err(|_| Error::Decode)
    }
}
impl Client {
    pub(crate) async fn owner_call(
        &self,
        id: &str,
        route: &str,
        payload: &impl Serialize,
    ) -> Result<Value, Error> {
        let identity = self.customer.as_ref().ok_or(Error::KeyMismatch)?;
        let vm = self.verified_vm(id, identity).await?;
        self.relay(id, &vm, identity, route, payload).await
    }
    async fn verified_vm(&self, id: &str, owner: &CustomerIdentity) -> Result<VerifiedVm, Error> {
        let body: Value = Self::send(self.origin_request(
            Method::GET,
            &["api", "boat", "sandboxes", id, "owner-identity"],
        )?)
        .await?;
        trust::attest(&body, trust::ROOT, owner)
    }
    async fn relay(
        &self,
        id: &str,
        vm: &VerifiedVm,
        owner: &CustomerIdentity,
        route: &str,
        payload: &impl Serialize,
    ) -> Result<Value, Error> {
        let request = RelayRequest::new(vm, owner, &format!("/{route}"), payload)?;
        let req = self
            .origin_request(
                Method::POST,
                &["api", "boat", "sandboxes", id, "owner-relay", route],
            )?
            .header("Boat-Auth", &request.auth)
            .json(&json!({"sealed":request.sealed}));
        #[derive(Deserialize)]
        struct Answer {
            encrypted: String,
        }
        let answer: Answer = Self::send(req).await?;
        request.open(vm, &answer.encrypted)
    }
    /// Deliver pending restore and provisioning keys only to the attested
    /// sandbox. Wait up to `timeout` for provisioning. On timeout an explicit
    /// call with the same sandbox ID resumes delivery without repeating create.
    pub async fn send_customer_keys(
        &self,
        id: &str,
        owner: &CustomerIdentity,
        timeout: Duration,
    ) -> Result<usize, Error> {
        #[derive(Deserialize)]
        struct Wrap {
            id: String,
            wrapped: String,
        }
        #[derive(Deserialize)]
        struct Pending {
            ready: Option<bool>,
            wraps: Vec<Wrap>,
        }
        tokio::time::timeout(timeout, async {
            loop {
                let pending: Pending = Self::send(
                    self.origin_request(Method::GET, &["api", "box", "boxes", id, "key-request"])?,
                )
                .await?;
                if pending.wraps.is_empty() {
                    return Ok(0);
                }
                if pending.ready != Some(true) {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                let vm = match self.verified_vm(id, owner).await {
                    Err(Error::KeyNotReady) => {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                    result => result?,
                };
                let mut keys = BTreeMap::new();
                for w in pending.wraps {
                    let data = owner.unwrap(&w.wrapped).map_err(|_| Error::KeyMismatch)?;
                    if keys
                        .insert(w.id, SecretString::new(STANDARD.encode(&data[..])))
                        .is_some()
                    {
                        return Err(Error::Decode);
                    }
                }
                #[derive(Serialize)]
                struct Keys {
                    keys: BTreeMap<String, SecretString>,
                }
                let count = keys.len();
                let answer = self
                    .relay(id, &vm, owner, "customer-keys", &Keys { keys })
                    .await?;
                if answer["success"] != true {
                    return Err(Error::Decode);
                }
                return Ok(count);
            }
        })
        .await
        .map_err(|_| Error::Transport)?
    }
}
