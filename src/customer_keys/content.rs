use super::CustomerIdentity;
use crate::{Client, Error};
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use rand_core::{OsRng, RngCore};
use ring::hmac;
use serde_json::json;
use zeroize::Zeroizing;

pub(super) struct ContentKey {
    id: String,
    key: Zeroizing<[u8; 32]>,
}
impl ContentKey {
    pub(super) async fn register(
        client: &Client,
        identity: &CustomerIdentity,
        query: &[(&str, &str)],
    ) -> Result<Self, Error> {
        let mut key = Zeroizing::new([0; 32]);
        OsRng.fill_bytes(&mut *key);
        let mut random = [0u8; 22];
        OsRng.fill_bytes(&mut random);
        let alphabet = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let id = format!(
            "kw_{}",
            random
                .map(|b| alphabet[b as usize % 62] as char)
                .into_iter()
                .collect::<String>()
        );
        let wrapped =
            age::encrypt(&identity.0.to_public(), &key[..]).map_err(|_| Error::KeyMismatch)?;
        let mac = hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, &key[..]),
            format!("boat-key-check:{id}").as_bytes(),
        );
        let check = mac.as_ref()[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let req=client.request(reqwest::Method::POST,&["account","key","content-wraps"])?.query(query).json(&json!({"wraps":[{"id":id,"wrapped":STANDARD.encode(wrapped),"recipient":identity.recipient(),"keyCheck":check}]}));
        Client::send_response(req).await?;
        Ok(Self { id, key })
    }
    pub(super) fn seal(&self, plain: &[u8]) -> Result<String, Error> {
        let mut iv = [0; 12];
        OsRng.fill_bytes(&mut iv);
        let aad = format!("bk1.{}", self.id);
        let body = Aes256Gcm::new((&*self.key).into())
            .encrypt(
                (&iv).into(),
                Payload {
                    msg: plain,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| Error::KeyMismatch)?;
        Ok(format!(
            "{aad}.{}",
            URL_SAFE_NO_PAD.encode([iv.as_slice(), &body].concat())
        ))
    }
}
