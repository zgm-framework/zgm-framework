//! `disconnect`: the access revoked at a provider that offers it, then the tokens and the
//! connection deleted, on a database, with secrets kept in memory and providers answering from
//! memory.

mod common;

use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{
    AccessToken, Integrations, IntegrationsError, OAuthClient, OAuthConnection, Provider,
};

use common::{MemoryHttp, MemorySecrets, built_with};

/// The application's tenant, under which lie the integrations every company shares, and another.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// Anna, whose the connection is, and Bob, who never connected.
const ANNA: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000aa);
const BOB: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000bb);

const CLIENT_ID: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000a1);
const CLIENT_SECRET: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000b2);
const REDIRECT_URI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000c3);

const GOOGLE_TOKENS: &str = r#"{"access_token":"ya29.a0","expires_in":3599,
    "refresh_token":"1//0g","scope":"https://www.googleapis.com/auth/drive.file",
    "token_type":"Bearer"}"#;
const INSTAGRAM_TOKENS: &str = r#"{"data":[{"access_token":"IGQshort","user_id":"17841400",
    "permissions":"instagram_business_basic"}]}"#;
const INSTAGRAM_LONG_LIVED: &str =
    r#"{"access_token":"IGQlong","token_type":"bearer","expires_in":5183944}"#;
const GOOGLE_REFRESHED: &str = r#"{"access_token":"ya29.new","expires_in":3599,
    "scope":"https://www.googleapis.com/auth/drive.file","token_type":"Bearer"}"#;

/// Google's answer to a token that works no more.
const INVALID_TOKEN: &str =
    r#"{"error":"invalid_token","error_description":"Token expired or revoked"}"#;

const REVOKE: &str = "https://oauth2.googleapis.com/revoke";

/// Anna connected through an integration of the application, as `start` and `finish` leave
/// her; the reads, writes and requests of connecting are forgotten.
struct Connected {
    integrations: Integrations,
    secrets: MemorySecrets,
    http: MemoryHttp,
    integration: OAuthClient,
    /// `None` when `finish` failed to write the tokens, and left the connection without them.
    connection: Option<OAuthConnection>,
}

async fn connected(pool: &PgPool, provider: Provider, tokens_written: bool) -> Connected {
    zgm_integrations::migrate(pool).await.unwrap();
    let secrets = MemorySecrets::default()
        .with(APP, CLIENT_ID, "123-abc.apps.googleusercontent.com")
        .with(APP, CLIENT_SECRET, "GOCSPX-s3cr3t")
        .with(APP, REDIRECT_URI, "https://leads.run/back");
    let http = MemoryHttp::default();
    let integrations = built_with(pool, secrets.clone(), http.clone());
    let integration = integrations
        .tenant_id(APP)
        .add_client(provider)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap();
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
    secrets.refuse_writes(!tokens_written);
    let connection = in_integration
        .finish()
        .owner_id(ANNA)
        .state(state)
        .code("4/0Ab-code")
        .call()
        .await
        .ok();
    secrets.refuse_writes(false);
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

async fn disconnect(
    integrations: &Integrations,
    tenant_id: Uuid,
    integration_id: Uuid,
    owner_id: Uuid,
) -> Result<(), IntegrationsError> {
    integrations
        .tenant_id(tenant_id)
        .integration_id(integration_id)
        .disconnect()
        .owner_id(owner_id)
        .call()
        .await
}

impl Connected {
    async fn disconnect(&self) -> Result<(), IntegrationsError> {
        disconnect(&self.integrations, APP, self.integration.id, ANNA).await
    }

    async fn token(&self) -> Result<AccessToken, IntegrationsError> {
        self.integrations
            .tenant_id(APP)
            .integration_id(self.integration.id)
            .access_token()
            .owner_id(ANNA)
            .call()
            .await
    }

    /// The id of Anna's connection, as the database has it.
    async fn id(&self, pool: &PgPool) -> Option<Uuid> {
        sqlx::query_scalar(
            "SELECT id FROM zgm_integrations.oauth_connections \
             WHERE oauth_client_id = $1 AND owner_id = $2",
        )
        .bind(self.integration.id)
        .bind(ANNA)
        .fetch_optional(pool)
        .await
        .unwrap()
    }

    /// The names of the tokens Anna's connection has in the secrets in memory.
    fn tokens(&self, id: Uuid) -> Vec<String> {
        self.secrets.names_of_owner(APP, "oauth_connection", id)
    }

    /// Sets the time of Anna's access token to `seconds` from now.
    async fn leave(&self, pool: &PgPool, seconds: f64) {
        sqlx::query(
            "UPDATE zgm_integrations.oauth_connections \
             SET access_token_expires_at = statement_timestamp() + make_interval(secs => $1)",
        )
        .bind(seconds)
        .execute(pool)
        .await
        .unwrap();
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

#[sqlx::test(migrations = false)]
async fn disconnecting_google_revokes_the_refresh_token_then_deletes_the_tokens_and_the_connection(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();
    anna.http.prepare([(200, "")]);

    anna.disconnect().await.unwrap();

    let requests = anna.http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].address, REVOKE);
    assert_eq!(
        requests[0].fields,
        [("token".to_owned(), "1//0g".to_owned())]
    );
    assert_eq!(
        anna.secrets.deletions(),
        [(APP, "oauth_connection".to_owned(), id)]
    );
    assert!(anna.tokens(id).is_empty());
    assert_eq!(anna.id(&pool).await, None);
    let error = anna.token().await.err().unwrap();
    assert!(matches!(error, IntegrationsError::NotConnected), "{error}");
}

#[sqlx::test(migrations = false)]
async fn disconnecting_instagram_sends_nothing_and_deletes_the_tokens_and_the_connection(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Instagram, true).await;
    let id = anna.id(&pool).await.unwrap();

    anna.disconnect().await.unwrap();

    assert!(anna.http.requests().is_empty());
    assert!(anna.secrets.reads_of_owners().is_empty());
    assert_eq!(
        anna.secrets.deletions(),
        [(APP, "oauth_connection".to_owned(), id)]
    );
    assert!(anna.tokens(id).is_empty());
    assert_eq!(anna.id(&pool).await, None);
}

#[sqlx::test(migrations = false)]
async fn a_refusal_of_google_still_ends_the_connection(pool: PgPool) {
    // Anna took the access back in the settings of her Google account first.
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();
    anna.http.prepare([(400, INVALID_TOKEN)]);

    anna.disconnect().await.unwrap();

    assert_eq!(anna.http.requests().len(), 1);
    assert!(anna.tokens(id).is_empty());
    assert_eq!(anna.id(&pool).await, None);
}

#[sqlx::test(migrations = false)]
async fn when_google_does_not_answer_nothing_is_deleted_and_the_connection_works(pool: PgPool) {
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();

    // No answer at all, then a failure of Google.
    let no_answer = anna.disconnect().await.err().unwrap();
    anna.http
        .prepare([(503, "<html>Service Unavailable</html>")]);
    let failed = anna.disconnect().await.err().unwrap();

    assert!(
        matches!(no_answer, IntegrationsError::Http(_)),
        "{no_answer}"
    );
    assert!(
        matches!(
            failed,
            IntegrationsError::ProviderRefused { status: 503, .. }
        ),
        "{failed}"
    );
    assert_eq!(anna.http.requests().len(), 2);
    assert!(anna.secrets.deletions().is_empty());
    assert_eq!(anna.tokens(id), ["access_token", "refresh_token"]);
    assert_eq!(anna.id(&pool).await, Some(id));
    assert_eq!(anna.token().await.unwrap().as_str(), "ya29.a0");
}

#[sqlx::test(migrations = false)]
async fn an_owner_without_a_connection_is_disconnected_with_nothing_to_do(pool: PgPool) {
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();
    let integration = anna.integration.id;

    // Bob, another integration of the tenant, and another tenant: nothing to end.
    let instagram = anna
        .integrations
        .tenant_id(APP)
        .add_client(Provider::Instagram)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap();
    disconnect(&anna.integrations, APP, integration, BOB)
        .await
        .unwrap();
    disconnect(&anna.integrations, APP, instagram.id, ANNA)
        .await
        .unwrap();
    disconnect(&anna.integrations, KOWALSKI, integration, ANNA)
        .await
        .unwrap();

    assert!(anna.http.requests().is_empty());
    assert!(anna.secrets.reads_of_owners().is_empty());
    assert!(anna.secrets.deletions().is_empty());
    assert_eq!(anna.id(&pool).await, Some(id));

    // Anna clicks twice, in two tabs.
    anna.http.prepare([(200, "")]);
    anna.disconnect().await.unwrap();
    anna.disconnect().await.unwrap();

    assert_eq!(anna.http.requests().len(), 1);
    assert_eq!(anna.secrets.deletions().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_connection_without_tokens_is_disconnected_without_a_revocation(pool: PgPool) {
    // `finish` wrote the connection, and could not write its tokens.
    let anna = connected(&pool, Provider::Google, false).await;
    assert!(anna.connection.is_none());
    let id = anna.id(&pool).await.unwrap();
    assert!(anna.tokens(id).is_empty());

    anna.disconnect().await.unwrap();

    assert!(anna.http.requests().is_empty());
    assert_eq!(anna.secrets.deletions().len(), 1);
    assert_eq!(anna.id(&pool).await, None);
}

#[sqlx::test(migrations = false)]
async fn tokens_that_cannot_be_deleted_leave_the_connection_and_the_next_click_ends_it(
    pool: PgPool,
) {
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();
    anna.secrets.refuse_deletions(true);
    anna.http.prepare([(200, "")]);

    let error = anna.disconnect().await.err().unwrap();

    assert!(matches!(error, IntegrationsError::Secrets(_)), "{error}");
    assert_eq!(anna.id(&pool).await, Some(id));
    assert_eq!(anna.tokens(id), ["access_token", "refresh_token"]);

    // The access is revoked already, so Google refuses the token the next time.
    anna.secrets.refuse_deletions(false);
    anna.http.prepare([(400, INVALID_TOKEN)]);

    anna.disconnect().await.unwrap();

    assert!(anna.tokens(id).is_empty());
    assert_eq!(anna.id(&pool).await, None);
}

#[sqlx::test(migrations = false)]
async fn a_disconnection_waits_for_a_refresh_and_leaves_no_token(pool: PgPool) {
    let anna = connected(&pool, Provider::Google, true).await;
    let id = anna.id(&pool).await.unwrap();
    anna.leave(&pool, -60.0).await;
    anna.http.hold();
    anna.http.prepare([(200, GOOGLE_REFRESHED), (200, "")]);

    let integrations = anna.integrations.clone();
    let integration = anna.integration.id;
    let refreshing = tokio::spawn(async move {
        integrations
            .tenant_id(APP)
            .integration_id(integration)
            .access_token()
            .owner_id(ANNA)
            .call()
            .await
    });
    until_requests(&anna.http, 1).await;
    let integrations = anna.integrations.clone();
    let disconnecting =
        tokio::spawn(async move { disconnect(&integrations, APP, integration, ANNA).await });
    until_waiting_for_a_lock(&pool).await;
    anna.http.release();

    assert_eq!(refreshing.await.unwrap().unwrap().as_str(), "ya29.new");
    disconnecting.await.unwrap().unwrap();
    let requests = anna.http.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].address, REVOKE);
    // The new access token the refresh wrote went with the rest.
    assert!(anna.tokens(id).is_empty());
    assert_eq!(anna.id(&pool).await, None);
}
