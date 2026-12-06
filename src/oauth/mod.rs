//! Sign in with Boat using authorization code + S256 PKCE. Register your app in
//! Boat first. Use a public client on devices and a confidential client only
//! on a server. The application owns browser navigation and callback handling.

mod authorization;
mod lifecycle;
mod protocol;
#[cfg(test)]
mod tests;

pub use authorization::PendingAuthorization;
pub use protocol::OAuthError;
pub use protocol::Tokens;

use reqwest::Url;
use serde::Deserialize;

use crate::{client::transport, SecretString};
use protocol::{checked, decode};

const ISSUER: &str = "https://boat.dev";

/// OAuth client with discovered endpoints. Reuse across sign-in attempts.
#[derive(Clone)]
pub struct BoatOAuth {
    http: reqwest::Client,
    issuer: String,
    authorize: Url,
    token: Url,
    revoke: Url,
    client_id: String,
    secret: Option<SecretString>,
    redirect: Url,
    redirect_text: String,
}

impl BoatOAuth {
    /// Discover the Boat endpoints for a CLI, desktop, or mobile app.
    pub async fn public(client_id: &str, redirect_uri: &str) -> Result<Self, OAuthError> {
        Self::discover(ISSUER, client_id, redirect_uri, None).await
    }

    /// Discover the Boat endpoints for a server-side app with a client secret.
    pub async fn confidential(
        client_id: &str,
        redirect_uri: &str,
        secret: SecretString,
    ) -> Result<Self, OAuthError> {
        Self::discover(ISSUER, client_id, redirect_uri, Some(secret)).await
    }

    async fn discover(
        issuer: &str,
        client_id: &str,
        redirect_uri: &str,
        secret: Option<SecretString>,
    ) -> Result<Self, OAuthError> {
        #[derive(Deserialize)]
        struct Metadata {
            issuer: String,
            authorization_endpoint: String,
            token_endpoint: String,
            revocation_endpoint: String,
        }
        let redirect = Url::parse(redirect_uri).map_err(|_| OAuthError::Configuration)?;
        if client_id.is_empty()
            || redirect.host().is_none()
            || !clean(&redirect)
            || !(redirect.scheme() == "https"
                || (secret.is_none()
                    && redirect.scheme() == "http"
                    && redirect.host_str() == Some("localhost")))
            || redirect.query_pairs().any(|(k, _)| {
                matches!(
                    k.as_ref(),
                    "code" | "error" | "iss" | "state" | "error_description" | "error_uri"
                )
            })
        {
            return Err(OAuthError::Configuration);
        }
        let http = transport().build().map_err(|_| OAuthError::Configuration)?;
        let meta: Metadata = decode(
            checked(http.get(format!("{issuer}/.well-known/oauth-authorization-server"))).await?,
        )
        .await?;
        if meta.issuer != issuer {
            return Err(OAuthError::Discovery);
        }
        let origin = Url::parse(issuer)
            .map_err(|_| OAuthError::Discovery)?
            .origin();
        let endpoint = |s: &str| {
            let url = Url::parse(s).map_err(|_| OAuthError::Discovery)?;
            if url.origin() != origin || !clean(&url) {
                return Err(OAuthError::Discovery);
            }
            Ok(url)
        };
        Ok(Self {
            http,
            issuer: issuer.into(),
            authorize: endpoint(&meta.authorization_endpoint)?,
            token: endpoint(&meta.token_endpoint)?,
            revoke: endpoint(&meta.revocation_endpoint)?,
            client_id: client_id.into(),
            secret,
            redirect,
            redirect_text: redirect_uri.into(),
        })
    }

    async fn grant<'a>(
        &'a self,
        mut fields: Vec<(&'a str, &'a str)>,
    ) -> Result<Tokens, OAuthError> {
        // Own no secrets in default headers; send client authentication only on this form.
        fields.push(("client_id", &self.client_id));
        if let Some(secret) = &self.secret {
            fields.push(("client_secret", secret.expose_secret()));
        }
        protocol::tokens(checked(self.http.post(self.token.clone()).form(&fields)).await?).await
    }
}

fn clean(url: &Url) -> bool {
    url.username().is_empty() && url.password().is_none() && url.fragment().is_none()
}
