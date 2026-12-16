use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use reqwest::Url;
use std::fmt;

use crate::Error;

/// Connection settings for the Boat API.
pub struct Config {
    pub(crate) base: Url,
    pub(crate) headers: HeaderMap,
    pub(crate) customer: Option<std::sync::Arc<crate::customer_keys::CustomerIdentity>>,
}

impl Config {
    /// Authenticate with a first-party Boat login session bearer token.
    /// This does not obtain a browser session or elevate an OAuth grant.
    pub fn from_session_token(token: &str) -> Result<Self, Error> {
        Self::bearer(token)
    }
    /// Configure the hosted Boat API with a bearer key.
    pub fn new(api_key: &str) -> Result<Self, Error> {
        Self::bearer(api_key)
    }

    /// Configure the hosted API with a delegated Boat OAuth access token.
    /// Use an organization selected during consent when setting `X-Boat-Org`.
    pub fn from_access_token(access_token: &str) -> Result<Self, Error> {
        Self::bearer(access_token)
    }

    fn bearer(value: &str) -> Result<Self, Error> {
        if value.is_empty() || !value.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(Error::Configuration);
        }
        let mut auth =
            HeaderValue::from_str(&format!("Bearer {value}")).map_err(|_| Error::Configuration)?;
        auth.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, auth);
        Ok(Self {
            base: Url::parse("https://boat.dev/api/v1").expect("valid hosted API URL"),
            headers,
            customer: None,
        })
    }

    /// Opt into customer-held encryption. This client will refuse protected
    /// routes it cannot send securely. Clones share the in-memory identity.
    pub fn with_customer_key(
        mut self,
        identity: std::sync::Arc<crate::customer_keys::CustomerIdentity>,
    ) -> Self {
        self.customer = Some(identity);
        self
    }

    /// Use a trusted HTTP(S) API root, including its path prefix.
    pub fn with_base_url(mut self, base: &str) -> Result<Self, Error> {
        let url = Url::parse(base).map_err(|_| Error::Configuration)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Configuration);
        }
        self.base = url;
        Ok(self)
    }

    /// Select an organization via the `X-Boat-Org` header.
    pub fn with_organization(mut self, organization: &str) -> Result<Self, Error> {
        if organization.trim().is_empty() {
            return Err(Error::Configuration);
        }
        let org = HeaderValue::from_str(organization).map_err(|_| Error::Configuration)?;
        self.headers.insert("x-boat-org", org);
        Ok(self)
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config").finish_non_exhaustive()
    }
}
