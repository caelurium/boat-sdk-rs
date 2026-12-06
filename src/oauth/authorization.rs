use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::Url;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};

use super::{BoatOAuth, OAuthError, Tokens};

/// One user's pending authorization. Retain this server-side or in app memory
/// for the initiating session. Exchange consumes it, including on denial.
pub struct PendingAuthorization {
    oauth: BoatOAuth,
    url: Url,
    verifier: String,
    state: String,
}

impl BoatOAuth {
    /// Begin a fresh sign-in with the requested scopes (e.g. `account.read`).
    pub fn begin(&self, scopes: &[&str]) -> Result<PendingAuthorization, OAuthError> {
        let random = || {
            let mut bytes = [0; 32];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| OAuthError::Random)?;
            Ok::<_, OAuthError>(URL_SAFE_NO_PAD.encode(bytes))
        };
        let verifier = random()?;
        let state = random()?;
        let challenge =
            URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        let mut url = self.authorize.clone();
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", &self.redirect_text),
            ("scope", &scopes.join(" ")),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        Ok(PendingAuthorization {
            oauth: self.clone(),
            url,
            verifier,
            state,
        })
    }
}

impl PendingAuthorization {
    /// Open this URL in the user's browser.
    pub fn authorization_url(&self) -> &Url {
        &self.url
    }

    /// Validate the original callback destination, state, and issuer, then
    /// redeem the code once. The callback URL may contain secrets; do not log it.
    pub async fn exchange(self, callback_url: &str) -> Result<Tokens, OAuthError> {
        let url = Url::parse(callback_url).map_err(|_| OAuthError::Callback)?;
        let expected = &self.oauth.redirect;
        if !super::clean(&url) || url.origin() != expected.origin() || url.path() != expected.path()
        {
            return Err(OAuthError::Callback);
        }
        let pairs = url.query_pairs().collect::<Vec<_>>();
        let get = |name: &str| {
            let mut values = pairs
                .iter()
                .filter(|(k, _)| k == name)
                .map(|(_, v)| v.as_ref());
            let first = values.next();
            if values.next().is_some() {
                return Err(OAuthError::Callback);
            }
            Ok(first)
        };
        // Preserve registered query parameters, including repeated values.
        let mut registered = expected.query_pairs().collect::<Vec<_>>();
        let mut returned = pairs
            .iter()
            .filter(|(k, _)| expected.query_pairs().any(|(e, _)| e == *k))
            .cloned()
            .collect::<Vec<_>>();
        registered.sort();
        returned.sort();
        if registered != returned
            || get("state")? != Some(&self.state)
            || get("iss")? != Some(&self.oauth.issuer)
        {
            return Err(OAuthError::Callback);
        }
        let code = get("code")?;
        if let Some(error) = get("error")? {
            if code.is_some() {
                return Err(OAuthError::Callback);
            }
            return Err(OAuthError::authorization(error));
        }
        let code = code.filter(|c| !c.is_empty()).ok_or(OAuthError::Callback)?;
        self.oauth
            .grant(vec![
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.oauth.redirect_text),
                ("code_verifier", &self.verifier),
            ])
            .await
    }
}
