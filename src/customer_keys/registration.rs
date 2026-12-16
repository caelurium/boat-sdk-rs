use super::{content::ContentKey, CustomerIdentity};
use crate::{Client, Error, SecretString};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// Returned setup script; store it locally for sealed execution.
pub struct SavedSetupScript {
    /// Environment that owned this script.
    pub environment: String,
    /// Repository in that environment.
    pub repository: String,
    /// Environment version.
    pub version: u64,
    /// Decrypted script.
    pub contents: SecretString,
}
/// Result after activating the key. Key activation has succeeded even when
/// individual environment updates require another attempt.
pub struct KeyActivation {
    /// Setup scripts Boat no longer runs. Persist these on the customer's side.
    pub scripts: Vec<SavedSetupScript>,
    /// IDs of environments that could not be resealed (including version conflicts).
    pub pending_environments: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Challenge {
    token: SecretString,
    challenge: String,
}
impl Client {
    pub(super) async fn register_identity(
        &self,
        identity: &CustomerIdentity,
        path: &[&str],
    ) -> Result<Value, Error> {
        let public = identity.recipient();
        let challenge: Challenge = self
            .post_json(
                &["account", "key", "challenge"],
                &json!({"publicKey":public}),
            )
            .await?;
        let answer = identity
            .unwrap(&challenge.challenge)
            .map_err(|_| Error::KeyMismatch)?;
        #[derive(serde::Serialize)]
        struct Proof {
            token: SecretString,
            answer: SecretString,
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Registration {
            public_key: String,
            owner: super::OwnerBinding,
            proof: Proof,
            keeps_setup_scripts: u8,
            reseals_environments: bool,
        }
        let proof = Proof {
            token: challenge.token,
            answer: SecretString::new(STANDARD.encode(&answer[..])),
        };
        self.post_json(
            path,
            &Registration {
                public_key: public,
                owner: identity.owner_binding().map_err(|_| Error::KeyMismatch)?,
                proof,
                keeps_setup_scripts: 2,
                reseals_environments: true,
            },
        )
        .await
    }

    /// Generate and durably save an identity before activating it. A storage
    /// error aborts before any network request. Keep the saved copy even on
    /// transport failure: Boat may already have committed the registration.
    pub async fn create_customer_key<F, Fut>(
        &self,
        save: F,
    ) -> Result<(CustomerIdentity, KeyActivation), Error>
    where
        F: FnOnce(age::secrecy::SecretString) -> Fut,
        Fut: std::future::Future<Output = Result<(), Error>>,
    {
        let identity = CustomerIdentity::generate();
        save(identity.export_secret()).await?;
        let result = self.use_customer_key(&identity).await?;
        Ok((identity, result))
    }

    /// Prove possession, register the owner key and reseal existing environment
    /// data. Check `pending_environments` and persist returned scripts before
    /// reporting the operation as complete. Re-running with the same identity
    /// also attempts to reseal remaining plaintext environments.
    pub async fn use_customer_key(
        &self,
        identity: &CustomerIdentity,
    ) -> Result<KeyActivation, Error> {
        let api = self.first_party_api();
        let status: Value = api.get_json(&["account", "key"], &()).await?;
        match status["enabled"].as_bool() {
            Some(true) if status["key"]["publicKey"] != identity.recipient() => {
                return Err(Error::KeyMismatch)
            }
            Some(_) => {}
            None => return Err(Error::Decode),
        }
        let envs: Value = api
            .get_json(&["environments"], &[("include", "inboundAllow,httpsAllow")])
            .await?;
        let envs = envs["environments"].as_array().ok_or(Error::Decode)?;
        let status = api.register_identity(identity, &["account", "key"]).await?;
        if status["enabled"] != true || status["key"]["publicKey"] != identity.recipient() {
            return Err(Error::KeyMismatch);
        }
        let mut scripts = Vec::new();
        if let Some(list) = status["removedSetupScripts"].as_array() {
            for item in list {
                scripts.push(open_script(identity, item)?);
            }
        }
        let mut pending_environments = Vec::new();
        for env in envs {
            let id = env["id"].as_str().ok_or(Error::Decode)?;
            if reseal_environment(&api, identity, env, id).await.is_err() {
                pending_environments.push(id.into());
            }
        }
        Ok(KeyActivation {
            scripts,
            pending_environments,
        })
    }
}

async fn reseal_environment(
    client: &Client,
    identity: &CustomerIdentity,
    env: &Value,
    id: &str,
) -> Result<(), Error> {
    let vars = env["envContents"].as_str().ok_or(Error::Decode)?;
    let files = &env["secretFiles"];
    let seal_vars = !vars.is_empty() && !vars.starts_with("bk1.");
    let seal_files = match files {
        Value::Array(f) => !f.is_empty(),
        Value::String(s) if s.starts_with("bk1.") => false,
        _ => return Err(Error::Decode),
    };
    if !seal_vars && !seal_files {
        return Ok(());
    }
    let key = ContentKey::register(client, identity, &[("environment", id)]).await?;
    let mut update =
        json!({"basedOnVersion":env["latestVersionNumber"].as_u64().ok_or(Error::Decode)?});
    if seal_vars {
        update["envContents"] = json!(key.seal(vars.as_bytes())?);
    }
    if seal_files {
        let bytes = Zeroizing::new(serde_json::to_vec(files).map_err(|_| Error::Decode)?);
        update["secretFiles"] = json!(key.seal(&bytes)?);
    }
    Client::send_response(
        client
            .request(Method::PUT, &["environments", id])?
            .json(&update),
    )
    .await?;
    Ok(())
}
fn open_script(identity: &CustomerIdentity, item: &Value) -> Result<SavedSetupScript, Error> {
    let contents = if let Some(s) = item["script"].as_str() {
        SecretString::new(s)
    } else if let Some(envelope) = item["sealedEnvelope"].as_str() {
        let opened = identity
            .open_response(json!({"customerKeyWraps":[item["wrap"]],"script":envelope}))
            .map_err(|_| Error::KeyMismatch)?;
        let script = opened["script"]
            .as_str()
            .filter(|s| *s != envelope)
            .ok_or(Error::Decode)?;
        SecretString::new(script)
    } else {
        let file = STANDARD
            .decode(item["sealedScript"].as_str().ok_or(Error::Decode)?)
            .map_err(|_| Error::Decode)?;
        let plain =
            Zeroizing::new(age::decrypt(&identity.0, &file).map_err(|_| Error::KeyMismatch)?);
        SecretString::new(std::str::from_utf8(&plain).map_err(|_| Error::Decode)?)
    };
    Ok(SavedSetupScript {
        environment: item["environment"].as_str().ok_or(Error::Decode)?.into(),
        repository: item["repository"].as_str().ok_or(Error::Decode)?.into(),
        version: item["version"].as_u64().ok_or(Error::Decode)?,
        contents,
    })
}
