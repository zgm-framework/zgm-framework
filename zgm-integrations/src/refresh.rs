//! The refresh of the access token of a connection, the same for a call of the application and
//! for the loop of background jobs, and the reading of the token as it is.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::access_token::AccessToken;
use crate::error::IntegrationsError;
use crate::exchange;
use crate::integrations::Integrations;
use crate::provider::{Provider, Refresh};
use crate::repository::{self, ConnectionRow};

/// The type of owner of the tokens of a connection in the module of credentials, whose id is
/// the connection's.
pub(crate) const CONNECTION_OWNER_TYPE: &str = "oauth_connection";

/// The names of the tokens of a connection in the module of credentials.
pub(crate) const ACCESS_TOKEN: &str = "access_token";
pub(crate) const REFRESH_TOKEN: &str = "refresh_token";

/// Refreshes the access token of a connection the transaction has locked, at its provider, and
/// writes the new one: the token through the application's `Secrets`, with a new refresh token
/// if the provider gives one, then its time in the database. Any error leaves the time as it
/// was, so the next attempt refreshes again.
pub(crate) async fn refresh(
    integrations: &Integrations,
    transaction: &mut PgConnection,
    tenant_id: Uuid,
    provider: Provider,
    found: &ConnectionRow,
) -> Result<AccessToken, IntegrationsError> {
    let secrets = integrations.secrets();
    let http = integrations.http();
    let refreshed = match &provider.description().refresh {
        Refresh::WithRefreshToken { url, grant_type } => {
            let client_id = secrets
                .read_secret(tenant_id, found.client.secrets.client_id)
                .await?;
            let client_secret = secrets
                .read_secret(tenant_id, found.client.secrets.client_secret)
                .await?;
            let refresh_token = secrets
                .read_secret_of_owner(tenant_id, CONNECTION_OWNER_TYPE, found.id, REFRESH_TOKEN)
                .await?;
            exchange::refresh_with_refresh_token(
                http,
                url,
                grant_type,
                &client_id,
                &client_secret,
                &refresh_token,
            )
            .await?
        }
        Refresh::WithAccessToken { url, grant_type } => {
            let access_token = secrets
                .read_secret_of_owner(tenant_id, CONNECTION_OWNER_TYPE, found.id, ACCESS_TOKEN)
                .await?;
            exchange::refresh_access_token(http, url, grant_type, &access_token).await?
        }
    };

    secrets
        .write_secret(
            tenant_id,
            CONNECTION_OWNER_TYPE,
            found.id,
            ACCESS_TOKEN,
            &refreshed.access_token,
        )
        .await?;
    if let Some(refresh_token) = &refreshed.refresh_token {
        secrets
            .write_secret(
                tenant_id,
                CONNECTION_OWNER_TYPE,
                found.id,
                REFRESH_TOKEN,
                refresh_token,
            )
            .await?;
    }
    repository::set_access_token_lifetime(transaction, tenant_id, found.id, refreshed.expires_in)
        .await?;
    Ok(AccessToken::new(refreshed.access_token))
}

/// The access token of a connection as the module of credentials holds it.
pub(crate) async fn stored_access_token(
    integrations: &Integrations,
    tenant_id: Uuid,
    connection_id: Uuid,
) -> Result<AccessToken, IntegrationsError> {
    let token = integrations
        .secrets()
        .read_secret_of_owner(
            tenant_id,
            CONNECTION_OWNER_TYPE,
            connection_id,
            ACCESS_TOKEN,
        )
        .await?;
    Ok(AccessToken::new(token))
}
