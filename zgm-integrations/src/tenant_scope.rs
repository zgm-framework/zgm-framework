//! What the module does within one tenant.

use uuid::Uuid;

use crate::error::IntegrationsError;
use crate::integration_scope::IntegrationScope;
use crate::integrations::Integrations;
use crate::oauth_client::OAuthClient;
use crate::provider::Provider;
use crate::repository::{self, ClientSecrets};

/// The module within one tenant: every function of a tenant hangs from here, so none can be
/// called without the tenant, and none reaches past it.
#[derive(Debug, Clone)]
pub struct TenantScope {
    integrations: Integrations,
    tenant_id: Uuid,
}

#[bon::bon]
impl TenantScope {
    pub(crate) fn new(integrations: Integrations, tenant_id: Uuid) -> Self {
        Self {
            integrations,
            tenant_id,
        }
    }

    /// The module with one integration of the tenant, by the id [`add_client`](Self::add_client)
    /// gave, e.g. `7f3a…` for the application's Google client. Given without asking the
    /// database: the first function called says whether the tenant has it
    /// ([`IntegrationsError::NoSuchIntegration`]).
    pub fn integration_id(&self, integration_id: Uuid) -> IntegrationScope {
        IntegrationScope::new(self.integrations.clone(), self.tenant_id, integration_id)
    }

    /// Adds an OAuth client of the tenant with a provider, e.g. the application's Google
    /// client, and gives it with its id, through which people connect with it later.
    ///
    /// The client id, the client secret and the redirect URI are given as the UUIDs of three
    /// secrets a person entered in a module of credentials. Nothing checks that they exist: a
    /// secret that cannot be read is an error of that module when the client is used. A tenant
    /// may have several clients of one provider, e.g. one for Google Drive and another for Ads;
    /// each call adds a new one.
    ///
    /// One statement. An error when the database fails, [`IntegrationsError::Database`]; nothing
    /// is written then.
    #[builder]
    pub async fn add_client(
        &self,
        #[builder(start_fn)] provider: Provider,
        client_id_secret_id: Uuid,
        client_secret_secret_id: Uuid,
        redirect_uri_secret_id: Uuid,
    ) -> Result<OAuthClient, IntegrationsError> {
        let secrets = ClientSecrets {
            client_id: client_id_secret_id,
            client_secret: client_secret_secret_id,
            redirect_uri: redirect_uri_secret_id,
        };
        let mut connection = self.integrations.pool().acquire().await?;
        let id =
            repository::insert_client(&mut connection, self.tenant_id, provider, &secrets).await?;
        Ok(OAuthClient {
            id,
            tenant_id: self.tenant_id,
            provider,
            client_id_secret_id,
            client_secret_secret_id,
            redirect_uri_secret_id,
        })
    }
}
