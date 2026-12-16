use super::{Client, CustomerIdentity, Error, SecretString};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Local provider credentials, sent only inside the sandbox's sealed relay.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomerAiCredentials {
    /// Provider variables selected by the application.
    pub env: BTreeMap<String, SecretString>,
    /// Optional contents of a Codex auth.json, as text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_auth_json: Option<SecretString>,
    /// Select an active harness if required.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_agent_type: Option<String>,
}

/// One environment file delivered directly to a sandbox.
#[derive(Deserialize, Serialize)]
pub struct CustomerSecretFile {
    /// Destination inside the sandbox.
    pub path: String,
    /// Contents of this file.
    pub contents: SecretString,
}

/// Decrypted environment changes to deliver to a key-owned sandbox.
#[derive(Default)]
pub struct CustomerEnvironment {
    /// Environment variables.
    pub variables: BTreeMap<String, SecretString>,
    /// Files to write.
    pub files: Vec<CustomerSecretFile>,
    /// Variable names removed since the previous environment version.
    pub withdraw_variables: Vec<String>,
    /// Secret file paths removed since the previous version.
    pub remove_files: Vec<String>,
}

impl Client {
    /// Resolve all running targets for a named environment, following every
    /// page. Use explicit sandbox IDs instead when supplied by the user.
    pub async fn customer_environment_targets(&self, name: &str) -> Result<Vec<String>, Error> {
        let mut targets = std::collections::BTreeSet::new();
        let mut seen = std::collections::HashSet::new();
        let mut query = crate::sandbox::SandboxListQuery {
            state: Some("ready,idle,running".into()),
            limit: Some(200),
            ..Default::default()
        };
        loop {
            let page = self.list_sandboxes(&query).await?;
            targets.extend(
                page.sandboxes
                    .into_iter()
                    .filter(|s| s.environment.as_deref() == Some(name))
                    .map(|s| s.id),
            );
            let Some(more) = page.page_info.filter(|p| p.has_more) else {
                break;
            };
            let cursor = more
                .next_cursor
                .filter(|s| !s.is_empty())
                .ok_or(Error::Decode)?;
            if !seen.insert(cursor.clone()) {
                return Err(Error::Decode);
            }
            query.cursor = Some(cursor);
        }
        Ok(targets.into_iter().collect())
    }
    /// Load the latest named account environment for sealed delivery. Opens
    /// its wraps locally, including the JSON-encoded list of secret files.
    pub async fn load_customer_environment(
        &self,
        name: &str,
        identity: &CustomerIdentity,
    ) -> Result<CustomerEnvironment, Error> {
        let req = self
            .origin_request(reqwest::Method::GET, &["api", "boat", "environments"])?
            .query(&[("include", "inboundAllow,httpsAllow")]);
        let response = identity
            .open_response(Self::send(req).await?)
            .map_err(|_| Error::KeyMismatch)?;
        let mut envs = response["environments"]
            .as_array()
            .ok_or(Error::Decode)?
            .iter()
            .filter(|e| e["name"] == name || e["id"] == name);
        let env = envs.next().ok_or(Error::Request)?;
        if envs.next().is_some() {
            return Err(Error::Request);
        }
        let contents = env["envContents"].as_str().ok_or(Error::Decode)?;
        if contents.starts_with("bk1.") {
            return Err(Error::KeyMismatch);
        }
        let files = match env["secretFiles"].as_str() {
            Some(text) => serde_json::from_str(text),
            None => serde_json::from_value(env["secretFiles"].clone()),
        }
        .map_err(|_| Error::Decode)?;
        Ok(CustomerEnvironment {
            variables: parse_variables(contents),
            files,
            ..Default::default()
        })
    }
    /// Apply provider credentials to a verified sandbox. Read environment
    /// variables or the Codex auth file in the application; no process-global
    /// credentials are read implicitly. No plaintext fallback is attempted.
    pub async fn push_customer_ai(
        &self,
        id: &str,
        identity: &CustomerIdentity,
        input: &CustomerAiCredentials,
    ) -> Result<(), Error> {
        let vm = self.verified_vm(id, identity).await?;
        let reply = self
            .relay(id, &vm, identity, "customer-ai-credentials", input)
            .await?;
        if reply["success"] != true {
            return Err(Error::Decode);
        }
        Ok(())
    }

    /// Apply variables, then files, over the same verified VM channel. On a
    /// partial failure these assignments may be applied again to finish.
    pub async fn push_customer_environment(
        &self,
        id: &str,
        identity: &CustomerIdentity,
        input: &CustomerEnvironment,
    ) -> Result<(), Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Variables<'a> {
            environment: &'a BTreeMap<String, SecretString>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            withdraw_environment: &'a Vec<String>,
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Files<'a> {
            secret_files: &'a [CustomerSecretFile],
            #[serde(skip_serializing_if = "Vec::is_empty")]
            remove_dropped_secret_files: &'a Vec<String>,
        }
        let vm = self.verified_vm(id, identity).await?;
        let vars = Variables {
            environment: &input.variables,
            withdraw_environment: &input.withdraw_variables,
        };
        self.relay(id, &vm, identity, "update-environment", &vars)
            .await?;
        if !input.files.is_empty() || !input.remove_files.is_empty() {
            let files = Files {
                secret_files: &input.files,
                remove_dropped_secret_files: &input.remove_files,
            };
            self.relay(id, &vm, identity, "update-secrets", &files)
                .await?;
        }
        Ok(())
    }
}

fn parse_variables(contents: &str) -> BTreeMap<String, SecretString> {
    let mut env = BTreeMap::new();
    for line in contents
        .lines()
        .map(str::trim)
        .filter(|s| !s.starts_with('#'))
    {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().is_empty() {
            continue;
        }
        let unquote = |quote| {
            value
                .strip_prefix(quote)
                .and_then(|s| s.strip_suffix(quote))
        };
        let value = unquote('"').or_else(|| unquote('\'')).unwrap_or(value);
        env.insert(
            key.trim().to_owned(),
            SecretString::new(value.replace("\\n", "\n").replace("\\r", "\r")),
        );
    }
    env
}
