//! `zgm-integrations`: the connections of people with outside services over OAuth, such as
//! Google Drive or Instagram, kept in PostgreSQL under the tenants of an application.
//!
//! The module keeps no credentials: the client ids, the secrets and the tokens lie in a module
//! of credentials, which the application reaches for the module through [`Secrets`]. Nor does
//! it send requests itself: the application sends them for it through [`Http`].
//! [`migrate`] creates the tables. [`Integrations`] is the module, and within one tenant
//! ([`Integrations::tenant_id`]) [`TenantScope::add_client`] adds an OAuth client with a
//! [`Provider`], given as the UUIDs of its three secrets in the module of credentials, and
//! gives it as an [`OAuthClient`]. With one integration of the tenant
//! ([`TenantScope::integration_id`]), [`IntegrationScope::start`] starts a connection of a
//! person and gives the link to the consent screen of the provider, and
//! [`IntegrationScope::finish`] exchanges the code the person comes back with for tokens and
//! gives the connection, an [`OAuthConnection`]. [`IntegrationScope::access_token`] gives a
//! valid [`AccessToken`] of the connection, refreshed first when it has little time left, and
//! [`IntegrationScope::disconnect`] ends the connection, revoking its access at a provider that
//! offers it.
//!
//! `build()` starts two loops in the background, required by the builder with
//! `run_jobs_in_background`: every two minutes one deletes the notes of authorizations nobody
//! came back for, and once a day the other refreshes the tokens of connections nobody asks
//! for, before they die. A [`Job`] that fails goes to the application's function as a
//! [`JobError`], with the connection whose token could not be refreshed.

mod access_token;
mod error;
mod exchange;
mod http;
mod integration_scope;
mod integrations;
mod jobs;
mod link;
mod migrate;
mod oauth_client;
mod oauth_connection;
mod provider;
mod refresh;
mod repository;
mod secrets;
mod tenant_scope;

pub use access_token::AccessToken;
pub use error::IntegrationsError;
pub use http::{Http, HttpAnswer, HttpError};
pub use integration_scope::IntegrationScope;
pub use integrations::Integrations;
pub use jobs::{Job, JobError};
pub use migrate::migrate;
pub use oauth_client::OAuthClient;
pub use oauth_connection::OAuthConnection;
pub use provider::Provider;
pub use secrets::{Secrets, SecretsError};
pub use tenant_scope::TenantScope;
