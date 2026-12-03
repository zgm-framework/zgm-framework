//! The secrets the application gives the module.

use std::error::Error;

use async_trait::async_trait;
use uuid::Uuid;

/// Where the module reads the values of the secrets of an integration, e.g. its client id, by
/// the UUIDs the integration keeps, and writes, reads and deletes the tokens of a connection.
/// The application gives an implementation to the builder of
/// [`Integrations`](crate::Integrations), usually a few lines that hand the calls on to a module
/// of credentials; this module depends on no other module.
///
/// ```ignore
/// struct AppSecrets(zgm_credentials::Credentials<AppContext>, PgPool);
///
/// #[async_trait]
/// impl zgm_integrations::Secrets for AppSecrets {
///     async fn read_secret(&self, tenant_id: Uuid, secret_id: Uuid) -> Result<String, SecretsError> {
///         let context = AppContext::for_tenant(tenant_id);
///         self.0.read_by_id(&context, secret_id).await.map_err(SecretsError::new)
///     }
///
///     async fn write_secret(
///         &self,
///         tenant_id: Uuid,
///         owner_type: &str,
///         owner_id: Uuid,
///         name: &str,
///         value: &str,
///     ) -> Result<(), SecretsError> {
///         let context = AppContext::for_tenant(tenant_id);
///         let owner = Owner { owner_type: owner_type.to_owned(), owner_id };
///         let value = SecretValue::new(value.to_owned()).map_err(SecretsError::new)?;
///         self.0
///             .write_machine_secret(&self.1, &context, &owner, name, value)
///             .await
///             .map(|_| ())
///             .map_err(SecretsError::new)
///     }
///
///     async fn read_secret_of_owner(
///         &self,
///         tenant_id: Uuid,
///         owner_type: &str,
///         owner_id: Uuid,
///         name: &str,
///     ) -> Result<String, SecretsError> {
///         let context = AppContext::for_tenant(tenant_id);
///         let owner = Owner { owner_type: owner_type.to_owned(), owner_id };
///         let value = self.0.read_machine_secret(&context, &owner, name).await;
///         Ok(value.map_err(SecretsError::new)?.expose().to_owned())
///     }
///
///     async fn delete_secrets_of_owner(
///         &self,
///         tenant_id: Uuid,
///         owner_type: &str,
///         owner_id: Uuid,
///     ) -> Result<(), SecretsError> {
///         let context = AppContext::for_tenant(tenant_id);
///         let owner = Owner { owner_type: owner_type.to_owned(), owner_id };
///         self.0
///             .delete_machine_secrets_of_owner(&self.1, &context, &owner)
///             .await
///             .map(|_| ())
///             .map_err(SecretsError::new)
///     }
/// }
/// ```
///
/// The module gives only the tenant and the address of a secret, not what the secret is for:
/// the implementation needs to know nothing of integrations.
#[async_trait]
pub trait Secrets: Send + Sync + 'static {
    /// The value of the secret with this UUID in this tenant, e.g.
    /// `123-abc.apps.googleusercontent.com` for the client id of the application's Google
    /// integration.
    ///
    /// An error, e.g. there is no such secret, is the error of the operation: the caller gets
    /// [`IntegrationsError::Secrets`](crate::IntegrationsError::Secrets).
    async fn read_secret(&self, tenant_id: Uuid, secret_id: Uuid) -> Result<String, SecretsError>;

    /// Writes the secret with this name of this owner in this tenant, or overwrites its value,
    /// e.g. `write_secret(app_id, "oauth_connection", 9b1c…, "access_token", "ya29…")` for the
    /// access token of Anna's connection with Google. The owner is a connection of the module,
    /// `owner_type` is always `oauth_connection` and `owner_id` its id; the names are
    /// `access_token` and `refresh_token`. They are the columns of a machine secret in
    /// `zgm-credentials`.
    ///
    /// An error is the error of the operation: the caller gets
    /// [`IntegrationsError::Secrets`](crate::IntegrationsError::Secrets).
    async fn write_secret(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
        name: &str,
        value: &str,
    ) -> Result<(), SecretsError>;

    /// The value of the secret with this name of this owner in this tenant, as
    /// [`write_secret`](Self::write_secret) wrote it last, e.g.
    /// `read_secret_of_owner(app_id, "oauth_connection", 9b1c…, "refresh_token")` for the
    /// refresh token of Anna's connection with Google. The address is the same as in
    /// `write_secret`: in `zgm-credentials`, a machine secret.
    ///
    /// An error, e.g. there is no such secret, is the error of the operation: the caller gets
    /// [`IntegrationsError::Secrets`](crate::IntegrationsError::Secrets).
    async fn read_secret_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
        name: &str,
    ) -> Result<String, SecretsError>;

    /// Deletes every secret of this owner in this tenant, e.g.
    /// `delete_secrets_of_owner(app_id, "oauth_connection", 9b1c…)` for the tokens of Anna's
    /// connection with Google when she disconnects it. An owner with no secret is not an error:
    /// there is nothing to delete. In `zgm-credentials`, the machine secrets of an owner.
    ///
    /// An error is the error of the operation: the caller gets
    /// [`IntegrationsError::Secrets`](crate::IntegrationsError::Secrets).
    async fn delete_secrets_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
    ) -> Result<(), SecretsError>;
}

/// Why [`Secrets`] could not read, write or delete a secret. It wraps the implementation's own
/// error.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct SecretsError(Box<dyn Error + Send + Sync>);

impl SecretsError {
    /// Wraps the error of an implementation.
    pub fn new(error: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self(error.into())
    }
}
