use super::models::SnapshotDownloadResponse;
use crate::{
    client::{read_body, transport},
    Client, Error,
};
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"ASCENC1";
fn frames(mut bytes: &[u8], key: &[u8; 32], snapshot: &str) -> Result<Zeroizing<Vec<u8>>, Error> {
    let cipher = Aes256Gcm::new(key.into());
    let aad = format!("snapshot-frame:{snapshot}");
    let mut output = Zeroizing::new(Vec::new());
    if bytes.is_empty() {
        return Err(Error::Decode);
    }
    while !bytes.is_empty() {
        let header = bytes.strip_prefix(MAGIC).ok_or(Error::Decode)?;
        let (length, rest) = header.split_first_chunk::<4>().ok_or(Error::Decode)?;
        let (iv, rest) = rest.split_first_chunk::<12>().ok_or(Error::Decode)?;
        let (ct, next) = rest
            .split_at_checked(u32::from_le_bytes(*length) as usize)
            .ok_or(Error::Decode)?;
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    iv.into(),
                    Payload {
                        msg: ct,
                        aad: aad.as_bytes(),
                    },
                )
                .map_err(|_| Error::KeyMismatch)?,
        );
        output.extend_from_slice(&plain);
        bytes = next;
    }
    Ok(output)
}
impl Client {
    /// Download one manifest chunk, verify the ciphertext size and digest,
    /// then open every encrypted frame locally. `index` indexes `bundle.chunks`
    /// (across generations); `limit` caps the complete wire chunk in bytes.
    /// Returns the compressed chunk bytes, ready for snapshot reconstruction.
    pub async fn read_snapshot_chunk(
        &self,
        bundle: &SnapshotDownloadResponse,
        index: usize,
        limit: usize,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let chunk = bundle.chunks.get(index).ok_or(Error::Request)?;
        if chunk.size_bytes.is_some_and(|n| n > limit as u64) {
            return Err(Error::ResponseTooLarge);
        }
        let digest = chunk.sha256.clone().ok_or(Error::Decode)?;
        let url = reqwest::Url::parse(&chunk.signed_url).map_err(|_| Error::Decode)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(Error::Request);
        }
        let http = transport().build().map_err(|_| Error::Configuration)?;
        let data = read_body(Self::send_response(http.get(url)).await?, limit).await?;
        if chunk.size_bytes.is_some_and(|n| n != data.len() as u64) {
            return Err(Error::Decode);
        }
        let id = chunk.snapshot_id.clone();
        let key = if let Some(w) = bundle.snapshot_dek_wraps.get(&id) {
            Some(
                self.customer
                    .as_ref()
                    .ok_or(Error::KeyMismatch)?
                    .unwrap(&w.wrapped)
                    .map_err(|_| Error::KeyMismatch)?,
            )
        } else if let Some(raw) = bundle.snapshot_deks.get(&id) {
            let bytes = Zeroizing::new(
                STANDARD
                    .decode(raw.expose_secret())
                    .map_err(|_| Error::Decode)?,
            );
            Some(Zeroizing::new(
                bytes.as_slice().try_into().map_err(|_| Error::Decode)?,
            ))
        } else {
            None
        };
        tokio::task::spawn_blocking(move || {
            if format!("{:x}", Sha256::digest(&data)) != digest {
                return Err(Error::Decode);
            }
            match key {
                Some(key) => frames(&data, &key, &id),
                None if data.starts_with(MAGIC) => Err(Error::KeyMismatch),
                None => Ok(Zeroizing::new(data)),
            }
        })
        .await
        .map_err(|_| Error::Transport)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opens_frames_accepted_by_the_official_cli_and_rejects_modified_or_cut_frames() {
        // This synthetic two-frame archive was restored by the stock Boat CLI
        // against a loopback download manifest before this fixture was saved.
        let f: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/snapshot_frames.json"))
                .unwrap();
        let mut wire = STANDARD.decode(f["encrypted"].as_str().unwrap()).unwrap();
        let id = f["snapshotId"].as_str().unwrap();
        let key = std::array::from_fn(|i| i as u8);
        assert_eq!(
            *frames(&wire, &key, id).unwrap(),
            STANDARD.decode(f["compressed"].as_str().unwrap()).unwrap()
        );
        assert!(frames(&wire, &key, "other").is_err());
        wire.pop();
        assert!(frames(&wire, &key, id).is_err());
    }
}
