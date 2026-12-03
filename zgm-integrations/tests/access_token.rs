//! `access_token`: a valid access token of a connection, refreshed first when it has little
//! time left, on a database, with secrets kept in memory and providers answering from memory.

mod common;

use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{
    AccessToken, Integrations, IntegrationsError, OAuthClient, OAuthConnection, Provider,
};

use common::{Address, MemoryHttp, MemorySecrets, Written, built_with};

/// Two tenants: the application's own, under which lie the integrations every company shares,
/// and another one.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// Anna, whose the connection is, and Bob, who never connected.
const ANNA: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000aa);
const BOB: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000bb);

/// The UUIDs of the three secrets of the application's integrations, and their values in the
/// secrets in memory.
const CLIENT_ID: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000a1);
const CLIENT_SECRET: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000b2);
const REDIRECT_URI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000c3);
const CLIENT_ID_VALUE: &str = "123-abc.apps.googleusercontent.com";
const CLIENT_SECRET_VALUE: &str = "GOCSPX-s3cr3t";
const REDIRECT_URI_VALUE: &str = "https://leads.run/back/google";

/// The answers that connect Anna: Google's to the exchange of a code, and Instagram's two.
const GOOGLE_TOKENS: &str = r#"{"access_token":"ya29.a0","expires_in":3599,
    "refresh_token":"1//0g","scope":"https://www.googleapis.com/auth/drive.file",
    "token_type":"Bearer"}"#;
const INSTAGRAM_TOKENS: &str = r#"{"data":[{"access_token":"IGQshort","user_id":"17841400",
    "permissions":"instagram_business_basic,instagram_business_content_publish"}]}"#;
const INSTAGRAM_LONG_LIVED: &str =
    r#"{"access_token":"IGQlong","token_type":"bearer","expires_in":5183944}"#;

/// The answers to a refresh: Google's, as its documentation shows it, and Instagram's.
const GOOGLE_REFRESHED: &str = r#"{"access_token":"ya29.new","expires_in":3599,
    "scope":"https://www.googleapis.com/auth/drive.file","token_type":"Bearer"}"#;
const INSTAGRAM_REFRESHED: &str =
    r#"{"access_token":"IGQnew","token_type":"bearer","expires_in":5183944}"#;

/// Google's refusal of a refresh token whose access the person took back.
const INVALID_GRANT: &str =
    r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#;

const MINUTE: f64 = 60.0;
const DAY: f64 = 24.0 * 60.0 * MINUTE;

/// Anna connected through an integration of the application, as `start` and `finish` leave
/// her, with what the module was built with; the reads, writes and requests of connecting are
/// forgotten.
struct Connected {
    integrations: Integrations,
    secrets: MemorySecrets,
    http: MemoryHttp,
    integration: OAuthClient,
    connection: OAuthConnection,
}

async fn connected(pool: &PgPool, provider: Provider) -> Connected {
    zgm_integrations::migrate(pool).await.unwrap();
    let secrets = MemorySecrets::default()
        .with(APP, CLIENT_ID, CLIENT_ID_VALUE)
        .with(APP, CLIENT_SECRET, CLIENT_SECRET_VALUE)
        .with(APP, REDIRECT_URI, REDIRECT_URI_VALUE);
    let http = MemoryHttp::default();
    let integrations = built_with(pool, secrets.clone(), http.clone());
    let integration = add(&integrations, provider).await;
    let in_integration = integrations.tenant_id(APP).integration_id(integration.id);
    let link = in_integration
        .start()
        .owner_id(ANNA)
        .scopes(["a scope"])
        .call()
        .await
        .unwrap();
    let state = url::Url::parse(&link)
        .unwrap()
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1
        .into_owned();
    if provider == Provider::Google {
        http.prepare([(200, GOOGLE_TOKENS)]);
    } else {
        http.prepare([(200, INSTAGRAM_TOKENS), (200, INSTAGRAM_LONG_LIVED)]);
    }
    let connection = in_integration
        .finish()
        .owner_id(ANNA)
        .state(state)
        .code("4/0Ab-code")
        .call()
        .await
        .unwrap();
    secrets.forget();
    http.forget();
    Connected {
        integrations,
        secrets,
        http,
        integration,
        connection,
    }
}

async fn add(integrations: &Integrations, provider: Provider) -> OAuthClient {
    integrations
        .tenant_id(APP)
        .add_client(provider)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap()
}

/// `access_token` as the application calls it.
async fn access_token(
    integrations: &Integrations,
    tenant_id: Uuid,
    integration_id: Uuid,
    owner_id: Uuid,
) -> Result<AccessToken, IntegrationsError> {
    integrations
        .tenant_id(tenant_id)
        .integration_id(integration_id)
        .access_token()
        .owner_id(owner_id)
        .call()
        .await
}

impl Connected {
    /// Anna's access token.
    async fn token(&self) -> Result<AccessToken, IntegrationsError> {
        access_token(&self.integrations, APP, self.integration.id, ANNA).await
    }

    /// The address of a token of Anna's connection in the module of credentials.
    fn address(&self, name: &str) -> Address {
        Address {
            tenant_id: APP,
            owner_type: "oauth_connection".to_owned(),
            owner_id: self.connection.id,
            name: name.to_owned(),
        }
    }

    /// A write of a token of Anna's connection.
    fn written(&self, name: &str, value: &str) -> Written {
        Written {
            tenant_id: APP,
            owner_type: "oauth_connection".to_owned(),
            owner_id: self.connection.id,
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    /// Sets the time of Anna's access token to `seconds` from now, below zero for one that has
    /// run out, as if time had passed.
    async fn leave(&self, pool: &PgPool, seconds: f64) {
        sqlx::query(
            "UPDATE zgm_integrations.oauth_connections \
             SET access_token_expires_at = statement_timestamp() + make_interval(secs => $2) \
             WHERE id = $1",
        )
        .bind(self.connection.id)
        .bind(seconds)
        .execute(pool)
        .await
        .unwrap();
    }

    /// The seconds Anna's access token has left, by the clock of the database.
    async fn seconds_left(&self, pool: &PgPool) -> f64 {
        sqlx::query_scalar(
            "SELECT EXTRACT(EPOCH FROM access_token_expires_at - statement_timestamp())::float8 \
             FROM zgm_integrations.oauth_connections WHERE id = $1",
        )
        .bind(self.connection.id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// Asks for Anna's token in a task of its own, as another request of the application.
    fn token_in_a_task(&self) -> tokio::task::JoinHandle<Result<AccessToken, IntegrationsError>> {
        let integrations = self.integrations.clone();
        let integration_id = self.integration.id;
        tokio::spawn(async move { access_token(&integrations, APP, integration_id, ANNA).await })
    }
}

/// Waits until the providers got `count` requests.
async fn until_requests(http: &MemoryHttp, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while http.requests().len() < count {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the request came");
}

/// Waits until a statement of the test's database waits for a lock.
async fn until_waiting_for_a_lock(pool: &PgPool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting > 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("a statement waits for the lock");
}

fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[sqlx::test(migrations = false)]
async fn a_token_with_more_than_five_minutes_or_30_days_left_is_read_and_nothing_is_sent(
    pool: PgPool,
) {
    for (provider, left, expected) in [
        (Provider::Google, 6.0 * MINUTE, "ya29.a0"),
        (Provider::Instagram, 31.0 * DAY, "IGQlong"),
    ] {
        let anna = connected(&pool, provider).await;
        anna.leave(&pool, left).await;

        let token = anna.token().await.unwrap();

        assert_eq!(token.as_str(), expected);
        assert!(anna.http.requests().is_empty());
        assert!(anna.secrets.reads().is_empty());
        assert_eq!(
            anna.secrets.reads_of_owners(),
            [anna.address("access_token")]
        );
        assert!(anna.secrets.writes().is_empty());
    }
}

#[sqlx::test(migrations = false)]
async fn a_google_token_with_less_than_five_minutes_left_is_refreshed_with_the_refresh_token(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, 4.0 * MINUTE).await;
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    let token = anna.token().await.unwrap();

    assert_eq!(token.as_str(), "ya29.new");
    let requests = anna.http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].address, "https://oauth2.googleapis.com/token");
    assert_eq!(
        requests[0].fields,
        fields(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", "1//0g"),
            ("client_id", CLIENT_ID_VALUE),
            ("client_secret", CLIENT_SECRET_VALUE),
        ])
    );
    assert_eq!(
        anna.secrets.reads(),
        [(APP, CLIENT_ID), (APP, CLIENT_SECRET)]
    );
    assert_eq!(
        anna.secrets.reads_of_owners(),
        [anna.address("refresh_token")]
    );
    assert_eq!(
        anna.secrets.writes(),
        [anna.written("access_token", "ya29.new")]
    );
    let left = anna.seconds_left(&pool).await;
    assert!((3590.0..=3599.0).contains(&left), "{left}");

    // The next call reads the new token, and sends nothing.
    let again = anna.token().await.unwrap();

    assert_eq!(again.as_str(), "ya29.new");
    assert_eq!(anna.http.requests().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_google_token_that_has_run_out_is_refreshed_too(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -2.0 * DAY).await;
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    let token = anna.token().await.unwrap();

    assert_eq!(token.as_str(), "ya29.new");
    assert_eq!(anna.http.requests().len(), 1);
    assert!(anna.seconds_left(&pool).await > 3590.0);
}

#[sqlx::test(migrations = false)]
async fn a_new_refresh_token_of_google_replaces_the_old_one(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -1.0).await;
    anna.http.prepare([(
        200,
        r#"{"access_token":"ya29.new","expires_in":3599,"refresh_token":"1//0new"}"#,
    )]);

    anna.token().await.unwrap();

    assert_eq!(
        anna.secrets.writes(),
        [
            anna.written("access_token", "ya29.new"),
            anna.written("refresh_token", "1//0new"),
        ]
    );

    // The next refresh sends the new one.
    anna.leave(&pool, -1.0).await;
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    anna.token().await.unwrap();

    let requests = anna.http.requests();
    assert_eq!(requests[1].field("refresh_token"), "1//0new");
}

#[sqlx::test(migrations = false)]
async fn an_instagram_token_with_less_than_30_days_left_is_refreshed_with_itself(pool: PgPool) {
    let anna = connected(&pool, Provider::Instagram).await;
    anna.leave(&pool, 21.0 * DAY).await;
    anna.http.prepare([(200, INSTAGRAM_REFRESHED)]);

    let token = anna.token().await.unwrap();

    assert_eq!(token.as_str(), "IGQnew");
    let requests = anna.http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].address,
        "https://graph.instagram.com/refresh_access_token"
    );
    assert_eq!(
        requests[0].fields,
        fields(&[
            ("grant_type", "ig_refresh_token"),
            ("access_token", "IGQlong")
        ])
    );
    // Instagram's refresh needs no secret of the integration.
    assert!(anna.secrets.reads().is_empty());
    assert_eq!(
        anna.secrets.reads_of_owners(),
        [anna.address("access_token")]
    );
    assert_eq!(
        anna.secrets.writes(),
        [anna.written("access_token", "IGQnew")]
    );
    let left = anna.seconds_left(&pool).await;
    assert!((5183930.0..=5183944.0).contains(&left), "{left}");
}

#[sqlx::test(migrations = false)]
async fn another_owner_integration_or_tenant_has_no_connection(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    let instagram = add(&anna.integrations, Provider::Instagram).await;

    let bob = access_token(&anna.integrations, APP, anna.integration.id, BOB).await;
    let other_integration = access_token(&anna.integrations, APP, instagram.id, ANNA).await;
    let other_tenant = access_token(&anna.integrations, KOWALSKI, anna.integration.id, ANNA).await;

    for result in [bob, other_integration, other_tenant] {
        let error = result.err().unwrap();
        assert!(matches!(error, IntegrationsError::NotConnected), "{error}");
    }
    assert!(anna.http.requests().is_empty());
    assert!(anna.secrets.reads().is_empty());
    assert!(anna.secrets.reads_of_owners().is_empty());
}

#[sqlx::test(migrations = false)]
async fn a_refusal_is_an_error_even_while_the_old_token_works_and_the_next_call_asks_again(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, 4.0 * MINUTE).await;
    anna.http
        .prepare([(400, INVALID_GRANT), (400, INVALID_GRANT)]);

    for _ in 0..2 {
        let error = anna.token().await.err().unwrap();

        assert!(
            matches!(
                &error,
                IntegrationsError::ProviderRefused { status: 400, error: Some(word) }
                    if word == "invalid_grant"
            ),
            "{error}"
        );
    }
    assert_eq!(anna.http.requests().len(), 2);
    assert!(anna.secrets.writes().is_empty());
    let left = anna.seconds_left(&pool).await;
    assert!(left < 4.0 * MINUTE && left > 3.0 * MINUTE, "{left}");
    // The connection stays.
    let connections: i64 =
        sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_connections")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(connections, 1);
}

#[sqlx::test(migrations = false)]
async fn when_google_does_not_answer_the_old_token_that_still_works_is_given(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, 4.0 * MINUTE).await;

    // No answer at all, then a failure of Google, then "come back later".
    let no_answer = anna.token().await.unwrap();
    anna.http
        .prepare([(503, "<html>Service Unavailable</html>")]);
    let failed = anna.token().await.unwrap();
    anna.http
        .prepare([(429, r#"{"error":"rate_limit_exceeded"}"#)]);
    let later = anna.token().await.unwrap();

    for token in [no_answer, failed, later] {
        assert_eq!(token.as_str(), "ya29.a0");
    }
    // Each call tried again, and nothing was written.
    assert_eq!(anna.http.requests().len(), 3);
    assert!(anna.secrets.writes().is_empty());
    assert!(anna.seconds_left(&pool).await < 4.0 * MINUTE);
}

#[sqlx::test(migrations = false)]
async fn when_instagram_does_not_answer_the_old_token_that_still_works_is_given(pool: PgPool) {
    let anna = connected(&pool, Provider::Instagram).await;
    anna.leave(&pool, 21.0 * DAY).await;

    let token = anna.token().await.unwrap();

    assert_eq!(token.as_str(), "IGQlong");
    assert_eq!(anna.http.requests().len(), 1);
    assert!(anna.secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_the_provider_does_not_answer_and_the_old_token_has_run_out_it_is_an_error(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -1.0).await;

    let error = anna.token().await.err().unwrap();

    assert!(matches!(error, IntegrationsError::Http(_)), "{error}");
    assert!(anna.secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn an_answer_without_the_time_of_the_token_is_an_error_even_while_the_old_one_works(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, 4.0 * MINUTE).await;
    anna.http
        .prepare([(200, r#"{"access_token":"ya29.new","token_type":"Bearer"}"#)]);

    let error = anna.token().await.err().unwrap();

    assert!(
        matches!(error, IntegrationsError::UnexpectedAnswer("expires_in")),
        "{error}"
    );
    assert!(anna.secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn two_calls_at_once_send_one_refresh_and_both_get_the_new_token(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -MINUTE).await;
    anna.http.hold();
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    let first = anna.token_in_a_task();
    until_requests(&anna.http, 1).await;
    let second = anna.token_in_a_task();
    until_waiting_for_a_lock(&pool).await;
    anna.http.release();

    assert_eq!(first.await.unwrap().unwrap().as_str(), "ya29.new");
    assert_eq!(second.await.unwrap().unwrap().as_str(), "ya29.new");
    assert_eq!(anna.http.requests().len(), 1);
    assert_eq!(
        anna.secrets.writes(),
        [anna.written("access_token", "ya29.new")]
    );
}

#[sqlx::test(migrations = false)]
async fn while_one_call_refreshes_another_gets_the_old_token_that_still_works_at_once(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Instagram).await;
    anna.leave(&pool, 21.0 * DAY).await;
    anna.http.hold();
    anna.http.prepare([(200, INSTAGRAM_REFRESHED)]);

    let first = anna.token_in_a_task();
    until_requests(&anna.http, 1).await;
    // Given while the first call still waits for Instagram.
    let second = anna.token().await.unwrap();
    anna.http.release();

    assert_eq!(second.as_str(), "IGQlong");
    assert_eq!(first.await.unwrap().unwrap().as_str(), "IGQnew");
    assert_eq!(anna.http.requests().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_call_that_waited_for_a_refresh_that_got_no_token_is_not_refreshed(pool: PgPool) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -MINUTE).await;
    anna.http.hold();
    anna.http
        .prepare([(503, "<html>Service Unavailable</html>")]);

    let first = anna.token_in_a_task();
    until_requests(&anna.http, 1).await;
    let second = anna.token_in_a_task();
    until_waiting_for_a_lock(&pool).await;
    anna.http.release();

    let first = first.await.unwrap().err().unwrap();
    let second = second.await.unwrap().err().unwrap();
    assert!(
        matches!(
            first,
            IntegrationsError::ProviderRefused { status: 503, .. }
        ),
        "{first}"
    );
    assert!(
        matches!(second, IntegrationsError::NotRefreshed),
        "{second}"
    );
    // The second call did not try again itself.
    assert_eq!(anna.http.requests().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_new_token_that_cannot_be_written_leaves_the_time_and_the_next_call_refreshes_again(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google).await;
    anna.leave(&pool, -MINUTE).await;
    anna.secrets.refuse_writes(true);
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    let error = anna.token().await.err().unwrap();

    assert!(matches!(error, IntegrationsError::Secrets(_)), "{error}");
    assert!(anna.seconds_left(&pool).await < 0.0);

    anna.secrets.refuse_writes(false);
    anna.http.prepare([(200, GOOGLE_REFRESHED)]);

    let token = anna.token().await.unwrap();

    assert_eq!(token.as_str(), "ya29.new");
    assert_eq!(anna.http.requests().len(), 2);
    assert!(anna.seconds_left(&pool).await > 3590.0);
}
