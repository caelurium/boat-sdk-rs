use reqwest::StatusCode;
use std::fmt;

/// Failure configuring a client, sending a request, or processing a response.
#[derive(Clone)]
#[non_exhaustive]
pub enum Error {
    /// Invalid client configuration.
    Configuration,
    /// The registered customer key is missing or differs from the local identity.
    KeyMismatch,
    /// The sandbox has not yet attested an identity owned by the customer.
    KeyNotReady,
    /// This operation cannot send its protected inputs on the ordinary API route.
    RequiresSealedRoute,
    /// Provisioning was accepted. Retry `send_customer_keys` for these
    /// sandboxes; do not replay the provisioning operation.
    DeliveryPending {
        /// Sandbox IDs whose key delivery has not been confirmed.
        sandbox_ids: Vec<String>,
    },
    /// The VM acknowledged a sealed prompt but the public API could not
    /// supply the full typed run. Follow its events; do not resend it.
    OwnedPromptAccepted {
        /// Acknowledged prompt ID.
        prompt_id: String,
        /// Acknowledged conversation ID.
        conversation_id: String,
    },
    /// Invalid endpoint or unserializable request.
    Request,
    /// The connection or response body could not be read.
    Transport,
    /// Boat returned a non-success HTTP status.
    Api {
        /// HTTP status from the response.
        status: StatusCode,
        /// Boat's machine-readable error code, when provided.
        code: Option<String>,
        /// Boat's request identifier, when provided.
        request_id: Option<String>,
    },
    /// The successful response did not match the requested JSON type.
    Decode,
    /// The successful JSON response exceeded the client's size limit.
    ResponseTooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Configuration => "invalid Boat client configuration",
            Self::KeyMismatch => "Boat customer key does not match the local identity",
            Self::KeyNotReady => "sandbox is waiting for its customer-owned identity",
            Self::OwnedPromptAccepted { .. } => {
                "sandbox accepted sealed prompt; full run metadata unavailable"
            }
            Self::RequiresSealedRoute => "operation requires a sealed customer-key route",
            Self::DeliveryPending { .. } => {
                "sandbox provisioning accepted; sealed key delivery pending"
            }
            Self::Request => "invalid Boat API request",
            Self::Transport => "Boat API transport failed",
            Self::Api { status, .. } => return write!(f, "Boat API returned HTTP {status}"),
            Self::Decode => "invalid Boat API JSON response",
            Self::ResponseTooLarge => "Boat API JSON response exceeded size limit",
        })
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Error {}
