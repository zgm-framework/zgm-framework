//! The loop that refreshes, once a day, the tokens of connections nobody asks for, on a real
//! database, with secrets kept in memory and providers answering from memory. `build()` runs
//! the first pass at once, so a test writes the connections and their tokens by hand first and
//! builds the module after.

mod common;

use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{IntegrationsError, Job, OAuthConnection, Secrets};

use common::{MemoryHttp, MemorySecrets, Reported, built_reporting};

/// The application's tenant, under which lie the integrations every company shares.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);

/// Anna, Bob and Carol, whose the connections are.
const ANNA: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000aa);
const BOB: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000bb);
const CAROL: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000cc);

/// The UUIDs of the three secrets of the application's integrations, and their values in the
/// secrets in memory.
const CLIENT_ID: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000a1);
const CLIENT_SECRET: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000b2);
const REDIRECT_URI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000c3);
const CLIENT_ID_VALUE: &str = "123-abc.apps.googleusercontent.com";
const CLIENT_SECRET_VALUE: &str = "GOCSPX-s3cr3t";

const INSTAGRAM_REFRESHED: &str =
    r#"{"access_token":"IGQnew","token_type":"bearer","expires_in":5183944}"#;
const GOOGLE_REFRESHED: &str = r#"{"access_token":"ya29.new","expires_in":3599,
    "scope":"https://www.googleapis.com/auth/drive.file","token_type":"Bearer"}"#;
/// Instagram's refusal of a token whose access Kowalski took back, in the shape of its Graph
/// API.
const INSTAGRAM_REFUSED: &str =
    r#"{"error":{"message":"Error validating access token","type":"OAuthException","code":190}}"#;

const DAY: f64 = 24.0 * 60.0 * 60.0;

fn secrets_of_the_app() -> MemorySecrets {
    MemorySecrets::default()
        .with(APP, CLIENT_ID, CLIENT_ID_VALUE)
        .with(APP, CLIENT_SECRET, CLIENT_SECRET_VALUE)
}

/// Writes an integration of the application with SQL by hand and gives its id.
async fn integration(pool: &PgPool, provider: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id",
    )
    .bind(APP)
    .bind(provider)
    .bind(CLIENT_ID)
    .bind(CLIENT_SECRET)
    .bind(REDIRECT_URI)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Writes the connection of an owner through an integration with SQL by hand, its access token
/// running out `seconds` from now, below zero for one that has run out, and its tokens in the
/// secrets in memory: `{prefix}-access`, and `{prefix}-refresh` for Google.
async fn connection(
    pool: &PgPool,
    secrets: &MemorySecrets,
    integration_id: Uuid,
    owner_id: Uuid,
    seconds: f64,
    prefix: &str,
    with_refresh_token: bool,
) -> OAuthConnection {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_connections \
         (tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at) \
         VALUES ($1, $2, $3, '{a_scope}', statement_timestamp() + make_interval(secs => $4)) \
         RETURNING id",
    )
    .bind(APP)
    .bind(integration_id)
    .bind(owner_id)
    .bind(seconds)
    .fetch_one(pool)
    .await
    .unwrap();
    let access = format!("{prefix}-access");
    secrets
        .write_secret(APP, "oauth_connection", id, "access_token", &access)
        .await
        .unwrap();
    if with_refresh_token {
        let refresh = format!("{prefix}-refresh");
        secrets
            .write_secret(APP, "oauth_connection", id, "refresh_token", &refresh)
            .await
            .unwrap();
    }
    OAuthConnection {
        id,
        tenant_id: APP,
        integration_id,
        owner_id,
        scopes: vec!["a_scope".to_owned()],
    }
}

/// The seconds the access token of a connection has left, by the clock of the database.
async fn seconds_left(pool: &PgPool, id: Uuid) -> f64 {
    sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM access_token_expires_at - statement_timestamp())::float8 \
         FROM zgm_integrations.oauth_connections WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The access token of a connection as the secrets in memory hold it.
fn access_token_of(secrets: &MemorySecrets, id: Uuid) -> Option<String> {
    secrets.of_owner(&common::Address {
        tenant_id: APP,
        owner_type: "oauth_connection".to_owned(),
        owner_id: id,
        name: "access_token".to_owned(),
    })
}

/// Waits, for at most ten seconds, until the condition holds.
async fn until(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// The jobs of the errors reported, with whether each was of the database and had no
/// connection.
fn jobs_of(reported: &Reported) -> Vec<(Job, bool)> {
    reported
        .lock()
        .unwrap()
        .iter()
        .map(|error| {
            let of_the_database = matches!(error.error, IntegrationsError::Database(_));
            (error.job, of_the_database && error.connection.is_none())
        })
        .collect()
}

#[sqlx::test(migrations = false)]
async fn the_loop_refreshes_an_instagram_token_in_its_last_30_days_and_no_other(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let instagram = integration(&pool, "instagram").await;
    let anna = connection(&pool, &secrets, instagram, ANNA, 21.0 * DAY, "anna", false).await;
    let bob = connection(&pool, &secrets, instagram, BOB, 31.0 * DAY, "bob", false).await;
    let carol = connection(&pool, &secrets, instagram, CAROL, -DAY, "carol", false).await;
    secrets.forget();
    let http = MemoryHttp::answering([(200, INSTAGRAM_REFRESHED)]);

    let (_integrations, reported) = built_reporting(&pool, secrets.clone(), http.clone());
    until("Anna's token is refreshed", || {
        access_token_of(&secrets, anna.id).as_deref() == Some("IGQnew")
    })
    .await;

    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].address,
        "https://graph.instagram.com/refresh_access_token"
    );
    assert_eq!(requests[0].field("access_token"), "anna-access");
    assert!(reported.lock().unwrap().is_empty());
    let anna_left = seconds_left(&pool, anna.id).await;
    assert!((5183900.0..=5183944.0).contains(&anna_left), "{anna_left}");
    assert!(seconds_left(&pool, bob.id).await > 30.0 * DAY);
    assert!(seconds_left(&pool, carol.id).await < 0.0);
    assert_eq!(
        access_token_of(&secrets, bob.id).as_deref(),
        Some("bob-access")
    );
    assert_eq!(
        access_token_of(&secrets, carol.id).as_deref(),
        Some("carol-access")
    );
}

#[sqlx::test(migrations = false)]
async fn the_loop_refreshes_a_google_connection_unused_for_five_months_and_no_other(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let google = integration(&pool, "google").await;
    let anna = connection(&pool, &secrets, google, ANNA, -151.0 * DAY, "anna", true).await;
    let bob = connection(&pool, &secrets, google, BOB, -149.0 * DAY, "bob", true).await;
    let carol = connection(&pool, &secrets, google, CAROL, -181.0 * DAY, "carol", true).await;
    secrets.forget();
    let http = MemoryHttp::answering([(200, GOOGLE_REFRESHED)]);

    let (_integrations, reported) = built_reporting(&pool, secrets.clone(), http.clone());
    until("Anna's token is refreshed", || {
        access_token_of(&secrets, anna.id).as_deref() == Some("ya29.new")
    })
    .await;

    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].address, "https://oauth2.googleapis.com/token");
    assert_eq!(requests[0].field("grant_type"), "refresh_token");
    assert_eq!(requests[0].field("refresh_token"), "anna-refresh");
    assert_eq!(requests[0].field("client_id"), CLIENT_ID_VALUE);
    assert_eq!(requests[0].field("client_secret"), CLIENT_SECRET_VALUE);
    assert!(reported.lock().unwrap().is_empty());
    assert!(seconds_left(&pool, anna.id).await > 3590.0);
    assert!(seconds_left(&pool, bob.id).await < -148.0 * DAY);
    assert!(seconds_left(&pool, carol.id).await < -180.0 * DAY);
}

#[sqlx::test(migrations = false)]
async fn a_connection_the_loop_cannot_refresh_is_an_error_with_it_and_the_next_is_refreshed(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let instagram = integration(&pool, "instagram").await;
    // Kowalski took the access of Anna's connection back; Bob's is fine.
    let anna = connection(&pool, &secrets, instagram, ANNA, 21.0 * DAY, "anna", false).await;
    let bob = connection(&pool, &secrets, instagram, BOB, 20.0 * DAY, "bob", false).await;
    secrets.forget();
    let http = MemoryHttp::answering([(400, INSTAGRAM_REFUSED), (200, INSTAGRAM_REFRESHED)]);

    let (_integrations, reported) = built_reporting(&pool, secrets.clone(), http.clone());
    until("Bob's token is refreshed", || {
        access_token_of(&secrets, bob.id).as_deref() == Some("IGQnew")
    })
    .await;

    assert!(seconds_left(&pool, anna.id).await < 21.0 * DAY);
    let reported = reported.lock().unwrap();
    assert_eq!(reported.len(), 1);
    assert_eq!(reported[0].job, Job::RefreshTokens);
    assert!(
        matches!(
            &reported[0].error,
            IntegrationsError::ProviderRefused { status: 400, error: Some(word) }
                if word == "OAuthException"
        ),
        "{}",
        reported[0].error
    );
    assert_eq!(reported[0].connection, Some(anna.clone()));
    assert_eq!(
        access_token_of(&secrets, anna.id).as_deref(),
        Some("anna-access")
    );
}

#[sqlx::test(migrations = false)]
async fn the_loop_leaves_a_connection_a_call_of_the_application_is_refreshing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let instagram = integration(&pool, "instagram").await;
    let anna = connection(&pool, &secrets, instagram, ANNA, 21.0 * DAY, "anna", false).await;
    let bob = connection(&pool, &secrets, instagram, BOB, 21.0 * DAY, "bob", false).await;
    secrets.forget();
    // A call of the application holds Anna's connection, as while it refreshes her token.
    let mut call = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM zgm_integrations.oauth_connections WHERE id = $1 FOR UPDATE")
        .bind(anna.id)
        .execute(&mut *call)
        .await
        .unwrap();
    let http = MemoryHttp::answering([(200, INSTAGRAM_REFRESHED)]);

    let (_integrations, reported) = built_reporting(&pool, secrets.clone(), http.clone());
    until("Bob's token is refreshed", || {
        access_token_of(&secrets, bob.id).as_deref() == Some("IGQnew")
    })
    .await;

    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].field("access_token"), "bob-access");
    assert!(reported.lock().unwrap().is_empty());
    call.rollback().await.unwrap();
    assert_eq!(
        access_token_of(&secrets, anna.id).as_deref(),
        Some("anna-access")
    );
}

#[tokio::test(start_paused = true)]
async fn the_loop_refreshes_at_once_then_once_a_day_and_a_failed_pass_has_no_connection() {
    // A pool that is closed: every pass fails at once, with no database at all.
    let pool = PgPool::connect_lazy("postgres://nobody@localhost/nothing").unwrap();
    pool.close().await;

    let (_integrations, reported) =
        built_reporting(&pool, MemorySecrets::default(), MemoryHttp::default());
    let refreshes = |reported: &Reported| {
        jobs_of(reported)
            .into_iter()
            .filter(|(job, _)| *job == Job::RefreshTokens)
            .collect::<Vec<_>>()
    };
    let let_the_loops_run = || async {
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    };

    let_the_loops_run().await;
    assert_eq!(refreshes(&reported), [(Job::RefreshTokens, true)]);

    // Not again within the day, while the notes are tried every two minutes.
    tokio::time::advance(Duration::from_hours(23)).await;
    let_the_loops_run().await;
    assert_eq!(refreshes(&reported).len(), 1);
    assert!(
        jobs_of(&reported)
            .iter()
            .filter(|(job, _)| *job == Job::DeleteExpiredAuthorizations)
            .count()
            >= 2
    );

    tokio::time::advance(Duration::from_hours(1)).await;
    let_the_loops_run().await;
    assert_eq!(
        refreshes(&reported),
        [(Job::RefreshTokens, true), (Job::RefreshTokens, true)]
    );
}
