use crate::SecretString;

use super::{protocol::checked, BoatOAuth, OAuthError, Tokens};

impl BoatOAuth {
    /// Exchange the current refresh token for a new token pair. Serialize this
    /// operation per connection (including across workers) and atomically save
    /// both replacements before releasing the lock. The old access token is
    /// invalid immediately; construct a new API client with the replacement.
    ///
    /// This method does not retry. If the response is lost, Boat documents a
    /// one-minute window for the same refresh request. Reusing an old token
    /// later can revoke the entire grant. An `invalid_grant` needs a new sign-in.
    pub async fn refresh(&self, refresh_token: &SecretString) -> Result<Tokens, OAuthError> {
        self.grant(vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose_secret()),
        ])
        .await
    }

    /// Disconnect the grant by submitting its refresh token to Boat's
    /// revocation endpoint. Success can have an empty body. Remove the saved
    /// credentials after success and coordinate with any in-flight refresh.
    pub async fn revoke(&self, refresh_token: &SecretString) -> Result<(), OAuthError> {
        checked(
            self.http
                .post(self.revoke.clone())
                .form(&[("token", refresh_token.expose_secret())]),
        )
        .await?;
        Ok(())
    }
}
