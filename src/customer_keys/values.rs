use super::{CustomerIdentity, KeyError};
use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::collections::HashMap;
use zeroize::Zeroizing;

type Keys = HashMap<String, Zeroizing<[u8; 32]>>;

impl CustomerIdentity {
    /// Open text and sealed JSON in a Boat response with `customerKeyWraps`.
    /// Plain responses pass through. All data keys remain in this process.
    pub fn open_response(&self, mut response: Value) -> Result<Value, KeyError> {
        let Some(wraps) = response
            .as_object_mut()
            .and_then(|o| o.remove("customerKeyWraps"))
        else {
            return Ok(response);
        };
        let mut keys = Keys::new();
        for wrap in wraps.as_array().ok_or(KeyError)? {
            let id = wrap["id"].as_str().ok_or(KeyError)?;
            if !valid_id(id) || keys.contains_key(id) {
                return Err(KeyError);
            }
            keys.insert(
                id.to_owned(),
                self.unwrap(wrap["wrapped"].as_str().ok_or(KeyError)?)?,
            );
        }
        open_tree(&mut response, &keys, 0)?;
        fill_logs(&mut response)?;
        Ok(response)
    }
}

fn fill_logs(out: &mut Value) -> Result<(), KeyError> {
    let Some(offset) = out["offset"].as_u64().filter(|_| out["data"] == "") else {
        return Ok(());
    };
    let Some(chunks) = out["chunks"].as_array() else {
        return Ok(());
    };
    let mut bytes = Zeroizing::new(Vec::new());
    for chunk in chunks {
        let text = chunk["data"].as_str().ok_or(KeyError)?;
        if text.starts_with("bk1.") {
            return Err(KeyError);
        }
        bytes.extend_from_slice(text.as_bytes());
    }
    let first = chunks
        .first()
        .map(|c| c["offset"].as_u64().ok_or(KeyError))
        .transpose()?
        .unwrap_or(0);
    let start = offset.saturating_sub(first).min(bytes.len() as u64) as usize;
    let text = String::from_utf8_lossy(&bytes[start..]);
    out["data"] = Value::String(if out["encoding"] == "base64" {
        base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
    } else {
        text.into_owned()
    });
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.len() == 25 && id.starts_with("kw_") && id[3..].bytes().all(|b| b.is_ascii_alphanumeric())
}

fn open_text(text: &str, keys: &Keys) -> Result<Option<Zeroizing<Vec<u8>>>, KeyError> {
    let Some((aad, encoded)) = text.rsplit_once('.') else {
        return Ok(None);
    };
    let Some(id) = aad.strip_prefix("bk1.").filter(|id| valid_id(id)) else {
        return Ok(None);
    };
    let Some(key) = keys.get(id) else {
        return Ok(None);
    };
    let bytes = URL_SAFE_NO_PAD.decode(encoded).map_err(|_| KeyError)?;
    let (nonce, body) = bytes.split_at_checked(12).ok_or(KeyError)?;
    Aes256Gcm::new((&**key).into())
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: aad.as_bytes(),
            },
        )
        .map(Zeroizing::new)
        .map(Some)
        .map_err(|_| KeyError)
}

fn open_tree(value: &mut Value, keys: &Keys, depth: usize) -> Result<(), KeyError> {
    if depth > 128 {
        return Err(KeyError);
    }
    match value {
        Value::String(s) => {
            if let Some(bytes) = open_text(s, keys)? {
                *s = std::str::from_utf8(&bytes)
                    .map_err(|_| KeyError)?
                    .to_owned();
            }
        }
        Value::Array(items) => {
            for item in items {
                open_tree(item, keys, depth + 1)?;
            }
        }
        Value::Object(map) => {
            if map.len() == 1 {
                if let Some(s) = map.get("$sealedJson").and_then(Value::as_str) {
                    if let Some(bytes) = open_text(s, keys)? {
                        *value = serde_json::from_slice(&bytes).map_err(|_| KeyError)?;
                    }
                    return Ok(());
                }
            }
            for item in map.values_mut() {
                open_tree(item, keys, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}
