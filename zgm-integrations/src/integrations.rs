//! The entry point of the module.

use std::fmt;
use std::sync::Arc;

use sqlx::PgPool;
use uuid::Uuid;

use crate::http::Http;
use crate::jobs::{Job, JobError, OnJobError, PASS, REFRESH_PASS, StopJobsOnDrop};
use crate::secrets::Secrets;
use crate::tenant_scope::TenantScope;

/// The module: the OAuth clients of the tenants and the connections of people through them.
///
/// ```no_run
/// # use uuid::Uuid;
/// # use zgm_integrations::{Http, Integrations, IntegrationsError, JobError, Provider, Secrets};
/// # async fn example(
/// #     pool: sqlx::PgPool,
/// #     app_secrets: impl Secrets,
/// #     app_http: impl Http,
/// #     app_id: Uuid,
/// #     anna_id: Uuid,
/// #     client_id: Uuid,
/// #     client_secret: Uuid,
/// #     redirect_uri: Uuid,
/// #     state: String,
/// #     code: String,
/// # ) -> Result<(), IntegrationsError> {
/// let integrations = Integrations::builder()
///     .pool(pool)
///     .secrets(app_secrets)
///     .http(app_http)
///     .run_jobs_in_background(|error: JobError| {
///         if let Some(connection) = &error.connection {
///             // e.g. ask connection.owner_id to connect connection.integration_id again
///         }
///         eprintln!("{}: {}", error.job, error.error);
///     })
///     .build();
/// let in_app = integrations.tenant_id(app_id);
/// let google = in_app
///     .add_client(Provider::Google)
///     .client_id_secret_id(client_id)
///     .client_secret_secret_id(client_secret)
///     .redirect_uri_secret_id(redirect_uri)
///     .call()
///     .await?;
/// let link: String = in_app
///     .integration_id(google.id)
///     .start()
///     .owner_id(anna_id)
///     .scopes(["https://www.googleapis.com/auth/drive.file"])
///     .call()
///     .await?;
/// // Anna's browser goes to the link, and comes back with a code and the state.
/// let connection = in_app
///     .integration_id(google.id)
///     .finish()
///     .owner_id(anna_id)
///     .state(state)
///     .code(code)
///     .call()
///     .await?;
/// // At 13:30 Anna uploads a file to her Drive, through the application.
/// let token = in_app
///     .integration_id(google.id)
///     .access_token()
///     .owner_id(anna_id)
///     .call()
///     .await?;
/// # Ok(())
/// # }
/// ```
///
/// The application builds it once, when it starts, after [`migrate`](crate::migrate), and
/// clones it where it needs it; a clone shares the pool, the secrets, the HTTP and the loops
/// of background jobs, which stop with the last clone: one deletes the notes nobody came back
/// for, the other refreshes the tokens nobody asks for.
///
/// Without `run_jobs_in_background` it does not build, so the loops cannot be forgotten,
///
/// ```compile_fail
/// # use zgm_integrations::{Http, Secrets};
/// # fn example(pool: sqlx::PgPool, secrets: impl Secrets, http: impl Http) {
/// let _ = zgm_integrations::Integrations::builder()
///     .pool(pool)
///     .secrets(secrets)
///     .http(http)
///     .build();
/// # }
/// ```
///
/// without `secrets` it does not either,
///
/// ```compile_fail
/// # fn example(pool: sqlx::PgPool, http: impl zgm_integrations::Http) {
/// let _ = zgm_integrations::Integrations::builder()
///     .pool(pool)
///     .http(http)
///     .run_jobs_in_background(|_| {})
///     .build();
/// # }
/// ```
///
/// and without `http` neither:
///
/// ```compile_fail
/// # fn example(pool: sqlx::PgPool, secrets: impl zgm_integrations::Secrets) {
/// let _ = zgm_integrations::Integrations::builder()
///     .pool(pool)
///     .secrets(secrets)
///     .run_jobs_in_background(|_| {})
///     .build();
/// # }
/// ```
#[derive(Clone)]
pub struct Integrations {
    pool: PgPool,
    secrets: Arc<dyn Secrets>,
    http: Arc<dyn Http>,
    /// `None` only in the loop's own copy, so that the loop does not keep itself running.
    stop_jobs: Option<Arc<StopJobsOnDrop>>,
}

/// Without the secrets and the HTTP, which the application's implementations hold.
impl fmt::Debug for Integrations {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Integrations")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

#[bon::bon]
impl Integrations {
    /// Builds the module on the application's pool of connections and starts its loops.
    /// Called outside a `tokio` runtime, it panics.
    #[builder]
    pub fn new(
        pool: PgPool,
        /// Reads the values of the secrets of an integration, e.g. its client id, by their
        /// UUIDs. Always required.
        #[builder(with = |secrets: impl Secrets| Arc::new(secrets) as Arc<dyn Secrets>)]
        secrets: Arc<dyn Secrets>,
        /// Sends the requests of the module to providers, e.g. the exchange of a code for
        /// tokens at Google. Always required.
        #[builder(with = |http: impl Http| Arc::new(http) as Arc<dyn Http>)]
        http: Arc<dyn Http>,
        /// Starts the loops of background jobs ([`Job`]): one deletes, every two minutes, the
        /// notes of authorizations whose time has run out; the other refreshes, once a day, the
        /// tokens of connections nobody asks for, before they die. Says what to do when a job
        /// fails, e.g. write it to the log, or ask the owner of a connection whose token could
        /// not be refreshed to connect again; the loops go on. Always required, so that the
        /// loops cannot be forgotten.
        #[builder(with = |on_error: impl Fn(JobError) + Send + Sync + 'static| Arc::new(on_error) as OnJobError)]
        run_jobs_in_background: OnJobError,
    ) -> Self {
        let mut integrations = Self {
            pool,
            secrets,
            http,
            stop_jobs: None,
        };
        let loops = [
            (Job::DeleteExpiredAuthorizations, PASS),
            (Job::RefreshTokens, REFRESH_PASS),
        ]
        .map(|(job, interval)| {
            let run =
                integrations
                    .clone()
                    .run_job(job, interval, Arc::clone(&run_jobs_in_background));
            tokio::spawn(run).abort_handle()
        });
        integrations.stop_jobs = Some(Arc::new(StopJobsOnDrop(loops.into())));
        integrations
    }

    /// The module within one tenant, e.g. the tenant of the application, under which lie the
    /// clients every company shares. Given without asking the database: the module does not
    /// know which tenants exist.
    pub fn tenant_id(&self, tenant_id: Uuid) -> TenantScope {
        TenantScope::new(self.clone(), tenant_id)
    }

    /// The pool of connections, for the functions of one tenant and the loops.
    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// The application's secrets, for the functions of one integration.
    pub(crate) fn secrets(&self) -> &dyn Secrets {
        self.secrets.as_ref()
    }

    /// The application's HTTP, for the functions of one integration.
    pub(crate) fn http(&self) -> &dyn Http {
        self.http.as_ref()
    }
}
