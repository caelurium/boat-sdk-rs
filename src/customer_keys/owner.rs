use super::{CustomerIdentity, KeyError};
use bech32::FromBase32;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use ssh_key::{
    private::Ed25519Keypair, Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey, SshSig,
};
use zeroize::Zeroizing;

const BIND: &str = "boat-owner-bind";

/// Public proof binding an age recipient to its derived SSH signing key.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerBinding {
    /// OpenSSH Ed25519 public key line.
    pub sign_pub: String,
    /// SSHSIG over Boat's binding message.
    pub sig: String,
}

fn message(recipient: &str, public: &PublicKey) -> Result<String, KeyError> {
    let bare = PublicKey::new(public.key_data().clone(), "")
        .to_openssh()
        .map_err(|_| KeyError)?;
    Ok(format!("boat-owner-bind/1\n{recipient}\n{bare}"))
}

impl CustomerIdentity {
    pub(super) fn signing_key(&self) -> Result<PrivateKey, KeyError> {
        let bytes = self.with_secret(|s| {
            let (_, encoded, _) = bech32::decode(s).map_err(|_| KeyError)?;
            Vec::<u8>::from_base32(&encoded)
                .map(Zeroizing::new)
                .map_err(|_| KeyError)
        })?;
        let mut seed = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(None, &bytes)
            .expand(b"boat-owner-sign/v1", &mut *seed)
            .map_err(|_| KeyError)?;
        PrivateKey::new(
            Ed25519Keypair::from_seed(&seed).into(),
            "boat-customer-owner",
        )
        .map_err(|_| KeyError)
    }

    /// Sign the public owner binding used during key registration and rotation.
    pub fn owner_binding(&self) -> Result<OwnerBinding, KeyError> {
        let sign = self.signing_key()?;
        let msg = message(&self.recipient(), sign.public_key())?;
        let sig = sign
            .sign(BIND, HashAlg::Sha512, msg.as_bytes())
            .map_err(|_| KeyError)?;
        Ok(OwnerBinding {
            sign_pub: sign.public_key().to_openssh().map_err(|_| KeyError)?,
            sig: sig.to_pem(LineEnding::LF).map_err(|_| KeyError)?,
        })
    }

    /// Verify both the binding signature and the expected signer derived from
    /// this identity. Rejects even a self-consistent binding by a different key.
    pub fn verify_owner_binding(&self, binding: &OwnerBinding) -> Result<(), KeyError> {
        let public = PublicKey::from_openssh(&binding.sign_pub).map_err(|_| KeyError)?;
        if public.algorithm() != Algorithm::Ed25519
            || public.key_data() != self.signing_key()?.public_key().key_data()
        {
            return Err(KeyError);
        }
        let signature = SshSig::from_pem(&binding.sig).map_err(|_| KeyError)?;
        public
            .verify(
                BIND,
                message(&self.recipient(), &public)?.as_bytes(),
                &signature,
            )
            .map_err(|_| KeyError)
    }
}
