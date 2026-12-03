//! The loop that deletes the notes of authorizations whose time has run out, on a real
//! database. `build()` runs the first pass at once, so a test writes the notes by hand first and
//! builds the module after.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{Integrations, IntegrationsError, Job};

use common::{MemoryHttp, MemorySecrets, built};

/// Two tenants, as the plain UUIDs the tables keep.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// Anna, whose the connections would be, as the plain UUID the application gives.
const ANNA: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000aa);

/// The module, built at this moment: its loop starts its first pass at once.
fn built_now(pool: &PgPool) -> Integrations {
    built(pool, MemorySecrets::default())
}

/// Writes an integration (an OAuth client) of a tenant with SQL by hand and gives its id.
async fn integration(pool: &PgPool, tenant_id: Uuid) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1, 'google', uuidv7(), uuidv7(), uuidv7()) \
         RETURNING id",
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Writes Anna's notes through an integration, `how_many` of them with states `{prefix}1`,
/// `{prefix}2`…, whose time runs out `in_minutes` from now; a negative number is in the past.
async fn notes(
    pool: &PgPool,
    tenant_id: Uuid,
    integration: Uuid,
    prefix: &str,
    how_many: i32,
    in_minutes: i32,
) {
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, pkce_verifier, scopes, expires_at) \
         SELECT $1, $2, $3, $4 || n, 'q7Lm', '{https://www.googleapis.com/auth/drive.file}', \
                statement_timestamp() + make_interval(mins => $6) \
         FROM generate_series(1, $5) AS n",
    )
    .bind(tenant_id)
    .bind(integration)
    .bind(ANNA)
    .bind(prefix)
    .bind(how_many)
    .bind(in_minutes)
    .execute(pool)
    .await
    .unwrap();
}

/// The states of the notes in the table, in order.
async fn states(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT state FROM zgm_integrations.oauth_authorizations ORDER BY state")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// Waits, for at most five seconds, until the table has `expected` notes.
async fn wait_for_notes(pool: &PgPool, expected: usize) {
    for _ in 0..500 {
        if states(pool).await.len() == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the table did not get to {expected} notes");
}

/// Lets the loops run until `reported` holds `expected` errors of deleting notes, and no
/// further: with the clock of `tokio` paused, a pass that is due runs within a few yields.
async fn let_the_loop_run(reported: &Mutex<Vec<(Job, bool)>>, expected: usize) {
    for _ in 0..100 {
        if deletions(reported).len() >= expected {
            break;
        }
        tokio::task::yield_now().await;
    }
}

/// The errors reported by the loop that deletes notes: the loop that refreshes tokens reports
/// too, once a day, and has tests of its own.
fn deletions(reported: &Mutex<Vec<(Job, bool)>>) -> Vec<(Job, bool)> {
    reported
        .lock()
        .unwrap()
        .iter()
        .copied()
        .filter(|(job, _)| *job == Job::DeleteExpiredAuthorizations)
        .collect()
}

#[sqlx::test(migrations = false)]
async fn an_expired_note_is_deleted_in_every_tenant_and_one_still_waiting_stays(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let of_the_app = integration(&pool, APP).await;
    let of_kowalski = integration(&pool, KOWALSKI).await;
    // Anna clicked "Connect Google" an hour ago and closed the tab; so she did under Kowalski;
    // and a minute ago she clicked again, and is at Google now.
    notes(&pool, APP, of_the_app, "closed", 1, -50).await;
    notes(&pool, KOWALSKI, of_kowalski, "kowalski", 1, -50).await;
    notes(&pool, APP, of_the_app, "at_google", 1, 9).await;

    let _integrations = built_now(&pool);
    wait_for_notes(&pool, 1).await;

    assert_eq!(states(&pool).await, ["at_google1"]);
}

#[sqlx::test(migrations = false)]
async fn one_pass_deletes_more_than_one_batch(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;
    // 250 notes a bot left an hour ago: two full batches and a half.
    notes(&pool, APP, google, "bot", 250, -50).await;

    let _integrations = built_now(&pool);

    wait_for_notes(&pool, 0).await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_pass_goes_to_the_function_for_errors_and_a_panic_there_does_not_end_the_loop() {
    // A pool that is closed: every pass fails at once, with no database at all.
    let pool = PgPool::connect_lazy("postgres://nobody@localhost/nothing").unwrap();
    pool.close().await;
    let reported: Arc<Mutex<Vec<(Job, bool)>>> = Arc::default();
    let reported_in_loop = Arc::clone(&reported);

    let _integrations = Integrations::builder()
        .pool(pool)
        .secrets(MemorySecrets::default())
        .http(MemoryHttp::default())
        .run_jobs_in_background(move |error| {
            let database = matches!(error.error, IntegrationsError::Database(_));
            reported_in_loop.lock().unwrap().push((error.job, database));
            panic!("the function for errors itself fails");
        })
        .build();

    // The first pass runs at once, then one every two minutes. The clock of the test is
    // paused, so three minutes pass in an instant, three times.
    for passes in 1..=4 {
        let_the_loop_run(&reported, passes).await;
        assert_eq!(
            deletions(&reported),
            [(Job::DeleteExpiredAuthorizations, true)].repeat(passes)
        );
        tokio::time::advance(Duration::from_mins(3)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn the_loop_ends_with_the_last_clone_of_the_module() {
    let pool = PgPool::connect_lazy("postgres://nobody@localhost/nothing").unwrap();
    pool.close().await;
    let reported: Arc<Mutex<Vec<(Job, bool)>>> = Arc::default();
    let reported_in_loop = Arc::clone(&reported);
    let integrations = Integrations::builder()
        .pool(pool)
        .secrets(MemorySecrets::default())
        .http(MemoryHttp::default())
        .run_jobs_in_background(move |error| {
            reported_in_loop.lock().unwrap().push((error.job, true));
        })
        .build();
    let in_app = integrations.tenant_id(APP);
    let_the_loop_run(&reported, 1).await;

    // The module is gone, but the module within a tenant still holds a clone.
    drop(integrations);
    tokio::time::advance(Duration::from_mins(3)).await;
    let_the_loop_run(&reported, 2).await;
    assert_eq!(deletions(&reported).len(), 2);
    let with_refreshing = reported.lock().unwrap().len();

    // The last clone is gone: no pass of either loop any more, however long the wait.
    drop(in_app);
    for _ in 0..3 {
        tokio::time::advance(Duration::from_hours(25)).await;
        let_the_loop_run(&reported, 3).await;
    }
    assert_eq!(reported.lock().unwrap().len(), with_refreshing);
}
