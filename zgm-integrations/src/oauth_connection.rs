//! A connection of a person with a provider.

use uuid::Uuid;

/// A connection of an owner through an integration, e.g. Anna's with Google through the
/// application's Google client, as [`IntegrationScope::finish`](crate::IntegrationScope::finish)
/// wrote it.
///
/// It holds no tokens: they lie in a module of credentials, with the connection as their owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthConnection {
    /// The id of the connection, a UUID v7, by which the application names it later. A
    /// connection made again keeps its id.
    pub id: Uuid,
    /// The tenant the connection lies under, the tenant of its integration.
    pub tenant_id: Uuid,
    /// The integration the connection was made through, e.g. `7f3a…`.
    pub integration_id: Uuid,
    /// Whose the connection is, e.g. Anna's id, as the application gave it.
    pub owner_id: Uuid,
    /// The scopes the person consented to, as the provider gave them back, e.g. only
    /// `https://www.googleapis.com/auth/drive.file` when Anna unticked the calendar.
    pub scopes: Vec<String>,
}
