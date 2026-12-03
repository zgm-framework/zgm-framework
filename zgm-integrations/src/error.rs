//! What can go wrong in the module.

use crate::http::HttpError;
use crate::secrets::SecretsError;

/// An error of the module.
#[derive(Debug, thiserror::Error)]
pub enum IntegrationsError {
    /// The database failed.
    #[error("the database failed: {0}")]
    Database(#[from] sqlx::Error),

    /// A migration of the module's schema failed.
    #[error("the migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    /// The application's [`Secrets`](crate::Secrets) could not read or write a secret, e.g.
    /// there is no secret with the UUID an integration keeps.
    #[error("the secrets failed: {0}")]
    Secrets(#[from] SecretsError),

    /// The tenant has no integration with the id given to
    /// [`TenantScope::integration_id`](crate::TenantScope::integration_id).
    #[error("there is no such integration in the tenant")]
    NoSuchIntegration,

    /// [`IntegrationScope::start`](crate::IntegrationScope::start) was given no scopes. A
    /// provider shows a page of an error instead of the consent screen then.
    #[error("no scopes were given")]
    NoScopes,

    /// The database gave a word that is no [`Provider`](crate::Provider). Only SQL written by
    /// hand can put one there, since the module's code writes only its own providers.
    #[error("the database holds a provider the module does not know: {0}")]
    UnknownProvider(String),

    /// The operating system gave no random bytes for the state or the PKCE verifier; nothing
    /// is written.
    #[error("the operating system gave no random bytes")]
    NoRandomness,

    /// [`IntegrationScope::finish`](crate::IntegrationScope::finish) found no note of an
    /// authorization with its state, of its integration and owner, whose time has not run out:
    /// the state is not known, was used already, is of another integration, tenant or person,
    /// or is more than ten minutes old. Which of these, the error does not say.
    #[error("there is no such authorization")]
    NoSuchAuthorization,

    /// The application's [`Http`](crate::Http) gave no answer of the provider, e.g. it could
    /// not be reached.
    #[error("the request to the provider failed: {0}")]
    Http(#[from] HttpError),

    /// The provider gave no answer within the limit of time of the module, 30 seconds.
    #[error("the provider did not answer in time")]
    TimedOut,

    /// The provider answered with a status other than one of success, e.g. `400` with
    /// `invalid_grant` for a code used already, or for a refresh token of a person who took
    /// the access back in the settings of their account. `error` is the provider's short word
    /// for the reason, when its answer has one; the rest of the answer is not kept.
    #[error("the provider refused with the status {status}: {}", error.as_deref().unwrap_or("no reason given"))]
    ProviderRefused {
        /// The status of the answer, e.g. `400`.
        status: u16,
        /// The provider's word for the reason, e.g. `invalid_grant`, or `OAuthException` for
        /// Instagram.
        error: Option<String>,
    },

    /// The provider answered with success, but without what the module needs, e.g. Google
    /// gave no `refresh_token`. It names what is missing, e.g. `refresh_token` or `JSON body`,
    /// never a value; nothing is written.
    #[error("the answer of the provider has no {0}")]
    UnexpectedAnswer(&'static str),

    /// [`IntegrationScope::access_token`](crate::IntegrationScope::access_token) found no
    /// connection of the owner through the integration: the owner never connected, or
    /// disconnected, or the tenant has no such integration. Which of these, the error does not
    /// say.
    #[error("the owner has no connection through the integration")]
    NotConnected,

    /// [`IntegrationScope::access_token`](crate::IntegrationScope::access_token) found the
    /// access token run out and being refreshed by another call at the same moment, waited for
    /// it, and that call got no new token, e.g. the provider did not answer it. This call does
    /// not try again itself, so that calls do not queue up, each waiting 30 seconds, behind a
    /// provider that does not answer; a call later tries again.
    #[error("the access token has run out, and another call refreshing it got no new one")]
    NotRefreshed,
}
