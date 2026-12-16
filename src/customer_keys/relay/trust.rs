use super::{Error, PublicKey, Value};
use crate::customer_keys::CustomerIdentity;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use bech32::FromBase32;
use ssh_key::{Algorithm, SshSig};

// The production boat-root principal authorized for boat-fleet, from
// @boatdev/sdk 1.17.0 src/owner/roots.ts. Release-only signers cannot sign fleets.
pub(super) const ROOT: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIN1aTO3q2LShGZK4GVJzEJPXdHdqMqnRAxQc6e0w9C/V";

pub(super) struct VerifiedVm {
    pub name: String,
    pub signing: PublicKey,
    pub encryption: [u8; 32],
}
fn field<'a>(obj: &'a Value, name: &str) -> Result<&'a str, Error> {
    obj[name].as_str().ok_or(Error::KeyMismatch)
}
fn public(text: &str) -> Result<PublicKey, Error> {
    let key = PublicKey::from_openssh(text).map_err(|_| Error::KeyMismatch)?;
    if key.algorithm() != Algorithm::Ed25519 {
        return Err(Error::KeyMismatch);
    }
    Ok(key)
}
pub(super) fn verify(key: &PublicKey, ns: &str, text: &str, sig: &str) -> Result<(), Error> {
    let signature = SshSig::from_pem(sig).map_err(|_| Error::KeyMismatch)?;
    key.verify(ns, text.as_bytes(), &signature)
        .map_err(|_| Error::KeyMismatch)
}
fn signed_json(key: &PublicKey, ns: &str, text: &str, sig: &str) -> Result<Value, Error> {
    verify(key, ns, text, sig)?;
    serde_json::from_str(text).map_err(|_| Error::Decode)
}
pub(super) fn attest(
    body: &Value,
    root: &str,
    identity: &CustomerIdentity,
) -> Result<VerifiedVm, Error> {
    let fleet = &body["fleet"];
    if fleet.is_null() || body["statement"].is_null() || body["statementSignature"].is_null() {
        return Err(Error::KeyNotReady);
    }
    let list = signed_json(
        &public(root)?,
        "boat-fleet",
        field(fleet, "text")?,
        field(fleet, "signature")?,
    )?;
    let vm = field(body, "vm")?;
    let node = field(body, "nodeId")?;
    if list["schema"] != "boat-fleet/1" || vm.is_empty() || vm.contains('\n') {
        return Err(Error::KeyMismatch);
    }
    let node_key = list["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["nodeId"] == node))
        .ok_or(Error::KeyMismatch)?;
    let statement = signed_json(
        &public(field(node_key, "identityKey")?)?,
        "boat-vm-statement",
        field(body, "statement")?,
        field(body, "statementSignature")?,
    )?;
    if statement["schema"] != "boat-vm-statement/2"
        || statement["nodeId"] != node
        || statement["vmName"] != vm
    {
        return Err(Error::KeyMismatch);
    }
    let mut owner = &statement["owner"];
    if !body["ownerChain"].is_null() {
        for link in body["ownerChain"].as_array().ok_or(Error::KeyMismatch)? {
            let r = &link["rotation"];
            let key = public(field(owner, "signPub")?)?;
            if r["v"] != 1
                || r["vm"] != vm
                || public(field(r, "from")?)?.key_data() != key.key_data()
                || !matches!(r["to"]["kind"].as_str(), Some("customer" | "boat-default"))
            {
                return Err(Error::KeyMismatch);
            }
            verify(
                &key,
                "boat-owner-rotate",
                &serde_json::to_string(r).map_err(|_| Error::Decode)?,
                field(link, "sig")?,
            )?;
            owner = &r["to"];
        }
    }
    let recipient = bech32::decode(&identity.recipient()).map_err(|_| Error::KeyMismatch)?;
    let raw = Vec::<u8>::from_base32(&recipient.1).map_err(|_| Error::KeyMismatch)?;
    let signer = identity.signing_key().map_err(|_| Error::KeyMismatch)?;
    let fresh = &statement["identityRefresh"];
    if owner["kind"] != "customer"
        || owner["encPub"] != URL_SAFE_NO_PAD.encode(raw)
        || public(field(owner, "signPub")?)?.key_data() != signer.public_key().key_data()
    {
        return Err(Error::KeyNotReady);
    }
    if fresh["afterRevoke"] != true
        || public(field(fresh, "owner")?)?.key_data() != signer.public_key().key_data()
    {
        return Err(Error::KeyNotReady);
    }
    let id = &statement["identity"];
    Ok(VerifiedVm {
        name: vm.into(),
        signing: public(field(id, "signPub")?)?,
        encryption: URL_SAFE_NO_PAD
            .decode(field(id, "encPub")?)
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or(Error::KeyMismatch)?,
    })
}
