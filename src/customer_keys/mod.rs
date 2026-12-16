//! Local cryptography for Boat customer-held keys.
mod account;
mod content;
mod ledger;
mod owner;
pub(crate) mod provision;
mod recovery;
mod registration;
mod relay;
mod rotation;
pub(crate) mod transport;
mod values;

pub use account::KeyPin;
pub use age::secrecy::ExposeSecret;
pub use owner::OwnerBinding;
pub use recovery::RecoveryTarget;
pub use registration::KeyActivation;
pub use registration::SavedSetupScript;
pub use relay::CustomerAiCredentials;
pub use relay::CustomerEnvironment;
pub use relay::CustomerSecretFile;

fn canonical(mut value: serde_json::Value) -> String {
    // Dependency features unify: consumers may enable serde_json/preserve_order.
    // Boat signs recursively sorted JSON regardless of the caller's features.
    value.sort_all_objects();
    value.to_string()
}

use std::{fmt, str::FromStr};
use zeroize::Zeroizing;

/// A local X25519 identity. No filesystem or network access is implicit.
pub struct CustomerIdentity(age::x25519::Identity);

impl CustomerIdentity {
    /// Generate an identity. Save it durably before registering its recipient.
    pub fn generate() -> Self {
        Self(age::x25519::Identity::generate())
    }

    /// Standard age recipient for this identity.
    pub fn recipient(&self) -> String {
        self.0.to_public().to_string()
    }

    /// Export the private identity explicitly for caller-managed storage.
    pub fn export_secret(&self) -> age::secrecy::SecretString {
        self.0.to_string()
    }

    /// Access the identity for the duration of a storage operation.
    pub fn with_secret<T>(&self, store: impl FnOnce(&str) -> T) -> T {
        store(self.export_secret().expose_secret())
    }

    pub(crate) fn unwrap(&self, wrapped: &str) -> Result<Zeroizing<[u8; 32]>, KeyError> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use std::io::Read;
        if wrapped.len() > 65536 {
            return Err(KeyError);
        }
        let file = STANDARD.decode(wrapped).map_err(|_| KeyError)?;
        let decryptor = age::Decryptor::new(file.as_slice()).map_err(|_| KeyError)?;
        let mut reader = decryptor
            .decrypt(std::iter::once(&self.0 as &dyn age::Identity))
            .map_err(|_| KeyError)?;
        let mut key = Zeroizing::new([0u8; 32]);
        reader.read_exact(&mut *key).map_err(|_| KeyError)?;
        if reader.read(&mut [0]).map_err(|_| KeyError)? != 0 {
            return Err(KeyError);
        }
        Ok(key)
    }
}

impl FromStr for CustomerIdentity {
    type Err = KeyError;
    fn from_str(file: &str) -> Result<Self, Self::Err> {
        file.lines()
            .map(str::trim)
            .find(|line| line.starts_with("AGE-SECRET-KEY-1"))
            .ok_or(KeyError)?
            .parse()
            .map(Self)
            .map_err(|_| KeyError)
    }
}

impl fmt::Debug for CustomerIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CustomerIdentity([REDACTED])")
    }
}

/// Invalid identity, wrap or sealed data. Input is never echoed.
#[derive(Debug)]
pub struct KeyError;
impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid customer key or sealed data")
    }
}
impl std::error::Error for KeyError {}
