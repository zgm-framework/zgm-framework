//! An OAuth client of a tenant.

use uuid::Uuid;

use crate::provider::Provider;

/// An OAuth client of a tenant: an application as it is registered with a provider, e.g. the
/// application's Google client, which every company shares under the tenant of the application.
///
/// It holds no values: the client id, the client secret and the redirect URI are three secrets
/// in a module of credentials, and the client holds their UUIDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthClient {
    /// The id of the client, a UUID v7, through which people connect with it later.
    pub id: Uuid,
    /// The tenant the client lies under.
    pub tenant_id: Uuid,
    /// The provider, e.g. Google.
    pub provider: Provider,
    /// The UUID of the secret with the client id the provider gave.
    pub client_id_secret_id: Uuid,
    /// The UUID of the secret with the client secret the provider gave.
    pub client_secret_secret_id: Uuid,
    /// The UUID of the secret with the address the provider sends people back to.
    pub redirect_uri_secret_id: Uuid,
}
