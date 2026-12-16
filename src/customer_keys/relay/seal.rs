use super::Error;
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

fn cipher(
    secret: &StaticSecret,
    peer: PublicKey,
    salt: &[u8],
    context: &str,
) -> Result<Aes256Gcm, Error> {
    let shared = secret.diffie_hellman(&peer);
    if !shared.was_contributory() {
        return Err(Error::KeyMismatch);
    }
    let mut key = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(salt), shared.as_bytes())
        .expand_multi_info(&[b"boat-seal/v1\0", context.as_bytes()], &mut *key)
        .map_err(|_| Error::KeyMismatch)?;
    Ok(Aes256Gcm::new((&*key).into()))
}
pub(super) fn seal(to: [u8; 32], plain: &[u8], context: &str) -> Result<String, Error> {
    let eph = StaticSecret::random_from_rng(OsRng);
    let public = PublicKey::from(&eph);
    let mut nonce = [0; 12];
    OsRng.fill_bytes(&mut nonce);
    let salt = [public.as_bytes().as_slice(), &to].concat();
    let ct = cipher(&eph, to.into(), &salt, context)?
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plain,
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| Error::KeyMismatch)?;
    Ok(format!(
        "s1.{}.{}.{}",
        B64.encode(public.as_bytes()),
        B64.encode(nonce),
        B64.encode(ct)
    ))
}
pub(super) fn open(
    key: &StaticSecret,
    wire: &str,
    context: &str,
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut parts = wire.split('.');
    if parts.next() != Some("s1") {
        return Err(Error::KeyMismatch);
    }
    let mut next = || {
        B64.decode(parts.next().ok_or(Error::KeyMismatch)?)
            .map_err(|_| Error::KeyMismatch)
    };
    let eph: [u8; 32] = next()?.try_into().map_err(|_| Error::KeyMismatch)?;
    let iv: [u8; 12] = next()?.try_into().map_err(|_| Error::KeyMismatch)?;
    let ciphertext = next()?;
    if parts.next().is_some() {
        return Err(Error::KeyMismatch);
    }
    let salt = [eph.as_slice(), PublicKey::from(key).as_bytes()].concat();
    cipher(key, eph.into(), &salt, context)?
        .decrypt(
            Nonce::from_slice(&iv),
            Payload {
                msg: &ciphertext,
                aad: context.as_bytes(),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::KeyMismatch)
}
