use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize};
use std::fmt;

use crate::{client::read_body, Error, SecretString};

/// OAuth errors omit callback URLs, provider descriptions, and raw bodies.
#[derive(Debug)]
#[non_exhaustive]
pub enum OAuthError {
    /// Invalid application settings.
    Configuration,
    /// Metadata issuer or endpoint did not match the trusted Boat origin.
    Discovery,
    /// Could not generate secure random bytes.
    Random,
    /// Callback validation failed before exchange.
    Callback,
    /// The user declined access.
    AccessDenied,
    /// The requested scopes are not available.
    InvalidScope,
    /// Boat rejected the request; known protocol codes are preserved.
    Server {
        /// HTTP status.
        status: StatusCode,
        /// Recognized OAuth error code.
        code: Option<&'static str>,
    },
    /// HTTP or bounded JSON decoding failure.
    Transport(Error),
}
impl OAuthError {
    pub(super) fn authorization(code: &str) -> Self {
        match code {
            "access_denied" => Self::AccessDenied,
            "invalid_scope" => Self::InvalidScope,
            _ => Self::Callback,
        }
    }
}
impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Boat OAuth: {self:?}")
    }
}
impl std::error::Error for OAuthError {}

/// Token pair and actual granted scopes. Secret fields redact debug output.
#[derive(Debug)]
pub struct Tokens {
    /// Bearer credential for Boat API calls.
    pub access_token: SecretString,
    /// Rotating credential for obtaining a replacement pair.
    pub refresh_token: SecretString,
    /// Lifetime of the access token in seconds from issuance.
    pub expires_in: u64,
    /// Granted scopes; may differ from what the app requested.
    pub scopes: Vec<String>,
}
pub(super) async fn checked(request: RequestBuilder) -> Result<Response, OAuthError> {
    let response = request
        .send()
        .await
        .map_err(|_| OAuthError::Transport(Error::Transport))?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    #[derive(Deserialize)]
    struct Failure {
        error: String,
    }
    let code = read_body(response, 64 * 1024)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<Failure>(&b).ok())
        .and_then(|e| {
            [
                "invalid_client",
                "invalid_grant",
                "invalid_scope",
                "invalid_request",
                "unsupported_grant_type",
                "temporarily_unavailable",
                "server_error",
            ]
            .into_iter()
            .find(|s| *s == e.error)
        });
    Err(OAuthError::Server { status, code })
}
pub(super) async fn decode<T: DeserializeOwned>(r: Response) -> Result<T, OAuthError> {
    let body = read_body(r, 64 * 1024)
        .await
        .map_err(OAuthError::Transport)?;
    serde_json::from_slice(&body).map_err(|_| OAuthError::Transport(Error::Decode))
}
pub(super) async fn tokens(r: Response) -> Result<Tokens, OAuthError> {
    #[derive(Deserialize)]
    struct Wire {
        access_token: SecretString,
        refresh_token: SecretString,
        token_type: String,
        scope: String,
        expires_in: u64,
    }
    let w: Wire = decode(r).await?;
    if !w.token_type.eq_ignore_ascii_case("bearer")
        || w.access_token.expose_secret().is_empty()
        || w.refresh_token.expose_secret().is_empty()
    {
        return Err(OAuthError::Transport(Error::Decode));
    }
    Ok(Tokens {
        access_token: w.access_token,
        refresh_token: w.refresh_token,
        expires_in: w.expires_in,
        scopes: w
            .scope
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect(),
    })
}
