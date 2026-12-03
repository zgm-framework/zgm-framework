//! The loops of the module, which `build()` starts: every two minutes one deletes, in batches,
//! the notes of authorizations whose time has run out, and once a day the other refreshes the
//! tokens of connections nobody asks for, before they die. Their intervals and batches are
//! constants of the module, as in `zgm-iam` and `zgm-limits`.

use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

use sqlx::PgConnection;
use tokio::task::AbortHandle;

use crate::error::IntegrationsError;
use crate::integrations::Integrations;
use crate::oauth_connection::OAuthConnection;
use crate::provider::Provider;
use crate::refresh;
use crate::repository::{self, ConnectionToKeepAlive, Waiting};

/// How many rows one batch takes at most. A batch of notes holds its rows until it is done;
/// `zgm-limits` measured that a hundred scattered rows keep that to a fraction of a second,
/// where a thousand took one to two seconds.
pub(crate) const BATCH_SIZE: i64 = 100;

/// The time between the passes that delete notes: a note is gone at most two minutes after its
/// time ran out. A pass with nothing to delete is one short query on the index of `expires_at`.
pub(crate) const PASS: Duration = Duration::from_mins(2);

/// The time between the passes that refresh tokens: once a day. A token is refreshed at most a
/// day after its window opens, and the windows are a month wide; a connection that cannot be
/// saved, e.g. one whose access was taken back, gets one attempt a day until its window closes.
/// A pass reads the connections without an index on the time of their tokens, once a day.
pub(crate) const REFRESH_PASS: Duration = Duration::from_hours(24);

/// The pause between two full batches of one pass, so that a large backlog, e.g. 50,000 notes
/// a bot left at once, goes at about 300 notes a second and does not keep the database busy.
pub(crate) const BATCH_PAUSE: Duration = Duration::from_millis(300);

/// A job of the loops. The application matches on it, so a new job breaks its `match` instead
/// of passing unseen. It prints as the name of the job, e.g. `delete_expired_authorizations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Deleting the notes of authorizations whose time has run out, in every tenant, every two
    /// minutes: e.g. Anna clicked "Connect Google" at 12:00 and closed the tab.
    DeleteExpiredAuthorizations,
    /// Refreshing the tokens of connections nobody asks for, in every tenant, once a day, before
    /// they die: Instagram's in their last 30 days, and Google's unused for five months, until
    /// six. E.g. Kowalski connected Instagram on 2 December, and the application publishes
    /// nothing until April.
    RefreshTokens,
}

/// The name of the job, for logs.
impl fmt::Display for Job {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Job::DeleteExpiredAuthorizations => "delete_expired_authorizations",
            Job::RefreshTokens => "refresh_tokens",
        })
    }
}

/// A job that failed. Its loop goes on, and tries again in its next pass.
#[derive(Debug)]
pub struct JobError {
    /// Which job failed.
    pub job: Job,
    /// Why.
    pub error: IntegrationsError,
    /// The connection whose token could not be refreshed, for an error of
    /// [`Job::RefreshTokens`] with one connection, e.g. Anna's with Instagram after Kowalski
    /// took the access back: the application can ask Anna to connect again before anything
    /// stops working. `None` for an error of a whole pass, e.g. of the database.
    pub connection: Option<OAuthConnection>,
}

/// What the application does with a [`JobError`]: the function it gives to
/// `run_jobs_in_background`, shared by the loops.
pub(crate) type OnJobError = Arc<dyn Fn(JobError) + Send + Sync>;

/// Stops the loops when the last clone of `Integrations` that holds it goes away.
pub(crate) struct StopJobsOnDrop(pub(crate) Vec<AbortHandle>);

impl Drop for StopJobsOnDrop {
    fn drop(&mut self) {
        for loop_task in &self.0 {
            loop_task.abort();
        }
    }
}

impl Integrations {
    /// The loop of one job: a pass at once, then one every `interval`. A pass that fails goes to
    /// `on_error` and runs again next time; the loop never stops on its own, not even when
    /// `on_error` panics.
    ///
    /// `self` here is the loop's own copy of the module, which holds no `StopJobsOnDrop`: with
    /// one it would keep itself running for ever.
    pub(crate) async fn run_job(self, job: Job, interval: Duration, on_error: OnJobError) {
        loop {
            match job {
                Job::DeleteExpiredAuthorizations => {
                    self.delete_expired_authorizations(&on_error).await;
                }
                Job::RefreshTokens => self.refresh_tokens(&on_error).await,
            }
            tokio::time::sleep(interval).await;
        }
    }

    /// One pass of deleting notes: batches until one is not full, or fails. A full batch means
    /// there may be more, so the next one follows after a short pause.
    async fn delete_expired_authorizations(&self, on_error: &OnJobError) {
        loop {
            match self.delete_batch().await {
                Ok(deleted) if deleted == BATCH_SIZE as u64 => {
                    tokio::time::sleep(BATCH_PAUSE).await;
                }
                Ok(_) => break,
                Err(error) => {
                    report(on_error, Job::DeleteExpiredAuthorizations, error, None);
                    break;
                }
            }
        }
    }

    /// Deletes one batch of notes and says how many went.
    async fn delete_batch(&self) -> Result<u64, IntegrationsError> {
        let mut connection = self.pool().acquire().await?;
        Ok(repository::delete_expired_authorizations(&mut connection, BATCH_SIZE).await?)
    }

    /// One pass of refreshing tokens: the providers in turn, each in batches of the connections
    /// in its window, each connection once. A connection that fails goes to `on_error` with
    /// itself, and the pass goes on; a batch that cannot be read ends the pass.
    async fn refresh_tokens(&self, on_error: &OnJobError) {
        for provider in Provider::ALL {
            let mut after = None;
            loop {
                let batch = match self.connections_to_keep_alive(provider, after).await {
                    Ok(batch) => batch,
                    Err(error) => {
                        report(on_error, Job::RefreshTokens, error, None);
                        return;
                    }
                };
                for due in &batch {
                    if let Err(error) = self.keep_alive(provider, due).await {
                        let connection = Some(due.connection.clone());
                        report(on_error, Job::RefreshTokens, error, connection);
                    }
                }
                if batch.len() < BATCH_SIZE as usize {
                    break;
                }
                after = batch.last().map(|due| due.row.id);
                tokio::time::sleep(BATCH_PAUSE).await;
            }
        }
    }

    /// One batch of the connections of a provider in its window, after the id `after`.
    async fn connections_to_keep_alive(
        &self,
        provider: Provider,
        after: Option<uuid::Uuid>,
    ) -> Result<Vec<ConnectionToKeepAlive>, IntegrationsError> {
        let mut connection = self.pool().acquire().await?;
        let window = &provider.description().kept_alive;
        Ok(repository::select_connections_to_keep_alive(
            &mut connection,
            provider,
            window,
            after,
            BATCH_SIZE,
        )
        .await?)
    }

    /// Refreshes the token of one connection, in a transaction that locks it, as a call of the
    /// application would.
    async fn keep_alive(
        &self,
        provider: Provider,
        due: &ConnectionToKeepAlive,
    ) -> Result<(), IntegrationsError> {
        let mut transaction = self.pool().begin().await?;
        let kept = self
            .keep_alive_locked(&mut transaction, provider, due)
            .await;
        match &kept {
            Ok(()) => transaction.commit().await?,
            // A rollback that fails leaves the connection of the pool broken, and the database
            // ends its transaction with it; the error of the refresh is the one to report.
            Err(_) => drop(transaction.rollback().await),
        }
        kept
    }

    /// Refreshes the token of a connection, unless a call of the application holds it now, it
    /// was refreshed since it was read, or it is gone.
    async fn keep_alive_locked(
        &self,
        transaction: &mut PgConnection,
        provider: Provider,
        due: &ConnectionToKeepAlive,
    ) -> Result<(), IntegrationsError> {
        let tenant_id = due.connection.tenant_id;
        let margin = provider.description().refresh_margin.as_secs_f64();
        let locked =
            repository::lock_connection(transaction, tenant_id, due.row.id, Waiting::No).await?;
        match locked {
            Some(seconds_left) if seconds_left < margin => {
                refresh::refresh(self, transaction, tenant_id, provider, &due.row).await?;
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Gives the error to the application's function, which must not be able to end the loop: a
/// panic in it would kill the loop's task for good, and nothing would say so. The panic is
/// dropped here; the function had its chance to report.
fn report(
    on_error: &OnJobError,
    job: Job,
    error: IntegrationsError,
    connection: Option<OAuthConnection>,
) {
    let job_error = JobError {
        job,
        error,
        connection,
    };
    let _panic = panic::catch_unwind(AssertUnwindSafe(|| on_error(job_error)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_prints_as_its_name() {
        assert_eq!(
            Job::DeleteExpiredAuthorizations.to_string(),
            "delete_expired_authorizations"
        );
        assert_eq!(Job::RefreshTokens.to_string(), "refresh_tokens");
    }
}
