//! `finish`: the note taken, the code exchanged at the provider, the connection and its tokens
//! written, on a database, with secrets kept in memory and providers answering from memory.

mod common;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{Integrations, IntegrationsError, OAuthClient, OAuthConnection, Provider};

use common::{MemoryHttp, MemorySecrets, Request, Written, built_with};

/// Two tenants: the application's own, under which lie the integrations every company shares,
/// and another one.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// Anna, whose the connection is, and Bob, signed in somewhere else; plain UUIDs the
/// application gives.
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

const DRIVE: &str = "https://www.googleapis.com/auth/drive.file";
const CALENDAR: &str = "https://www.googleapis.com/auth/calendar.readonly";
const BASIC: &str = "instagram_business_basic";
const PUBLISH: &str = "instagram_business_content_publish";

/// The code of the way back.
const CODE: &str = "4/0Ab-code";

/// Google's answer to the exchange of a code, for Drive only: Anna unticked the calendar.
const GOOGLE_TOKENS: &str = r#"{"access_token":"ya29.a0","expires_in":3599,
    "refresh_token":"1//0g","scope":"https://www.googleapis.com/auth/drive.file",
    "token_type":"Bearer"}"#;

/// Instagram's answers: the token of an hour, as its documentation shows it, then the one of 60
/// days.
const INSTAGRAM_TOKENS: &str = r#"{"data":[{"access_token":"IGQshort","user_id":"17841400",
    "permissions":"instagram_business_basic,instagram_business_content_publish"}]}"#;
const INSTAGRAM_LONG_LIVED: &str =
    r#"{"access_token":"IGQlong","token_type":"bearer","expires_in":5183944}"#;

fn secrets_of_the_app() -> MemorySecrets {
    MemorySecrets::default()
        .with(APP, CLIENT_ID, CLIENT_ID_VALUE)
        .with(APP, CLIENT_SECRET, CLIENT_SECRET_VALUE)
        .with(APP, REDIRECT_URI, REDIRECT_URI_VALUE)
}

async fn add(integrations: &Integrations, tenant_id: Uuid, provider: Provider) -> OAuthClient {
    integrations
        .tenant_id(tenant_id)
        .add_client(provider)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap()
}

/// What the way back carries after `start`: the state of the link. With the verifier of the
/// note, which only the database knows.
struct Started {
    state: String,
    pkce_verifier: Option<String>,
}

/// `start` for an owner, as when they click "Connect".
async fn started(
    integrations: &Integrations,
    integration: &OAuthClient,
    owner_id: Uuid,
    scopes: &[&str],
    pool: &PgPool,
) -> Started {
    let link = integrations
        .tenant_id(integration.tenant_id)
        .integration_id(integration.id)
        .start()
        .owner_id(owner_id)
        .scopes(scopes.iter().copied())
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
    let pkce_verifier = sqlx::query_scalar(
        "SELECT pkce_verifier FROM zgm_integrations.oauth_authorizations WHERE state = $1",
    )
    .bind(&state)
    .fetch_one(pool)
    .await
    .unwrap();
    Started {
        state,
        pkce_verifier,
    }
}

/// `finish` as the application calls it on the way back.
async fn finish(
    integrations: &Integrations,
    tenant_id: Uuid,
    integration_id: Uuid,
    owner_id: Uuid,
    state: &str,
) -> Result<OAuthConnection, IntegrationsError> {
    integrations
        .tenant_id(tenant_id)
        .integration_id(integration_id)
        .finish()
        .owner_id(owner_id)
        .state(state)
        .code(CODE)
        .call()
        .await
}

/// A connection as its row is, read with SQL by hand.
#[derive(Debug, sqlx::FromRow)]
struct Connection {
    id: Uuid,
    tenant_id: Uuid,
    oauth_client_id: Uuid,
    owner_id: Uuid,
    scopes: Vec<String>,
    /// How many seconds after the moment the row was last written its access token stops.
    token_lives_seconds: f64,
    /// The whole row as JSON, to look for what must not be there.
    whole: String,
}

async fn connections(pool: &PgPool) -> Vec<Connection> {
    sqlx::query_as(
        "SELECT id, tenant_id, oauth_client_id, owner_id, scopes, \
                extract(epoch FROM access_token_expires_at - updated_at)::float8 \
                    AS token_lives_seconds, \
                row_to_json(connection)::text AS whole \
         FROM zgm_integrations.oauth_connections AS connection ORDER BY created_at",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn notes(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_authorizations")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn token(owner_id: Uuid, name: &str, value: &str) -> Written {
    Written {
        tenant_id: APP,
        owner_type: "oauth_connection".to_owned(),
        owner_id,
        name: name.to_owned(),
        value: value.to_owned(),
    }
}

fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[sqlx::test(migrations = false)]
async fn finish_exchanges_the_code_at_google_and_writes_the_connection_then_its_tokens(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE, CALENDAR], &pool).await;

    let connection = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap();

    assert_eq!(
        connection,
        OAuthConnection {
            id: connection.id,
            tenant_id: APP,
            integration_id: google.id,
            owner_id: ANNA,
            // As Google gave them back, not as they were asked for.
            scopes: vec![DRIVE.to_owned()],
        }
    );
    assert_eq!(
        http.requests(),
        [Request {
            method: "POST",
            address: "https://oauth2.googleapis.com/token".to_owned(),
            fields: fields(&[
                ("grant_type", "authorization_code"),
                ("code", CODE),
                ("redirect_uri", REDIRECT_URI_VALUE),
                ("client_id", CLIENT_ID_VALUE),
                ("client_secret", CLIENT_SECRET_VALUE),
                ("code_verifier", begun.pkce_verifier.as_deref().unwrap()),
            ]),
        }]
    );
    let rows = connections(&pool).await;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        (row.id, row.tenant_id, row.oauth_client_id, row.owner_id),
        (connection.id, APP, google.id, ANNA)
    );
    assert_eq!(row.scopes, [DRIVE]);
    assert_eq!(row.token_lives_seconds, 3599.0);
    assert_eq!(
        secrets.writes(),
        [
            token(connection.id, "access_token", "ya29.a0"),
            token(connection.id, "refresh_token", "1//0g"),
        ]
    );
    // `start` read two secrets, `finish` all three, in the tenant of the integration.
    assert_eq!(
        secrets.reads()[2..],
        [(APP, CLIENT_ID), (APP, CLIENT_SECRET), (APP, REDIRECT_URI)]
    );
    assert_eq!(notes(&pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn instagram_exchanges_the_code_then_its_token_of_an_hour_for_one_of_60_days(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(200, INSTAGRAM_TOKENS), (200, INSTAGRAM_LONG_LIVED)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let instagram = add(&integrations, APP, Provider::Instagram).await;
    let begun = started(&integrations, &instagram, ANNA, &[BASIC, PUBLISH], &pool).await;

    let connection = finish(&integrations, APP, instagram.id, ANNA, &begun.state)
        .await
        .unwrap();

    assert_eq!(connection.scopes, [BASIC, PUBLISH]);
    // No verifier: Instagram has no PKCE.
    assert_eq!(
        http.requests(),
        [
            Request {
                method: "POST",
                address: "https://api.instagram.com/oauth/access_token".to_owned(),
                fields: fields(&[
                    ("grant_type", "authorization_code"),
                    ("code", CODE),
                    ("redirect_uri", REDIRECT_URI_VALUE),
                    ("client_id", CLIENT_ID_VALUE),
                    ("client_secret", CLIENT_SECRET_VALUE),
                ]),
            },
            Request {
                method: "GET",
                address: "https://graph.instagram.com/access_token".to_owned(),
                fields: fields(&[
                    ("grant_type", "ig_exchange_token"),
                    ("client_secret", CLIENT_SECRET_VALUE),
                    ("access_token", "IGQshort"),
                ]),
            },
        ]
    );
    let rows = connections(&pool).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].token_lives_seconds, 5_183_944.0);
    // The token of 60 days only, and no refresh token: Instagram gives none.
    assert_eq!(
        secrets.writes(),
        [token(connection.id, "access_token", "IGQlong")]
    );
    // Anna's id at Instagram would say whose the connection is.
    assert!(!rows[0].whole.contains("17841400"), "{}", rows[0].whole);
}

#[sqlx::test(migrations = false)]
async fn connecting_again_replaces_the_scopes_and_the_tokens_of_the_same_connection(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let again = r#"{"access_token":"ya29.b1","expires_in":3000,"refresh_token":"1//0h",
        "scope":"https://www.googleapis.com/auth/drive.file https://www.googleapis.com/auth/calendar.readonly"}"#;
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS), (200, again)]);
    let integrations = built_with(&pool, secrets.clone(), http);
    let google = add(&integrations, APP, Provider::Google).await;

    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    let first = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap();
    // A day later Anna connects again, now with the calendar.
    let begun = started(&integrations, &google, ANNA, &[DRIVE, CALENDAR], &pool).await;
    let second = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap();

    assert_eq!(second.id, first.id);
    let rows = connections(&pool).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].scopes, [DRIVE, CALENDAR]);
    assert_eq!(rows[0].token_lives_seconds, 3000.0);
    assert_eq!(
        secrets.writes()[2..],
        [
            token(first.id, "access_token", "ya29.b1"),
            token(first.id, "refresh_token", "1//0h"),
        ]
    );
}

#[sqlx::test(migrations = false)]
async fn a_note_of_another_person_integration_or_tenant_is_not_taken_and_nothing_is_sent(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let ads = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    let reads_of_start = secrets.reads().len();

    for (tenant_id, integration_id, owner_id, state) in [
        // Bob, signed in, comes back with Anna's state.
        (APP, google.id, BOB, begun.state.as_str()),
        // Through another integration of the tenant.
        (APP, ads.id, ANNA, &begun.state),
        // Under another tenant.
        (KOWALSKI, google.id, ANNA, &begun.state),
        // A state nobody started.
        (APP, google.id, ANNA, "a-state-nobody-started"),
    ] {
        let refused = finish(&integrations, tenant_id, integration_id, owner_id, state)
            .await
            .unwrap_err();
        assert!(
            matches!(refused, IntegrationsError::NoSuchAuthorization),
            "{refused}"
        );
    }

    assert!(http.requests().is_empty());
    assert_eq!(secrets.reads().len(), reads_of_start);
    assert!(connections(&pool).await.is_empty());
    // Anna's note is still there, and she can still finish.
    assert_eq!(notes(&pool).await, 1);
    finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
async fn a_state_is_taken_once_and_not_after_ten_minutes(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets_of_the_app(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let used = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    let late = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    sqlx::query(
        "UPDATE zgm_integrations.oauth_authorizations \
         SET expires_at = statement_timestamp() - interval '1 second' WHERE state = $1",
    )
    .bind(&late.state)
    .execute(&pool)
    .await
    .unwrap();

    finish(&integrations, APP, google.id, ANNA, &used.state)
        .await
        .unwrap();
    let twice = finish(&integrations, APP, google.id, ANNA, &used.state)
        .await
        .unwrap_err();
    let after_its_time = finish(&integrations, APP, google.id, ANNA, &late.state)
        .await
        .unwrap_err();

    assert!(
        matches!(twice, IntegrationsError::NoSuchAuthorization),
        "{twice}"
    );
    assert!(
        matches!(after_its_time, IntegrationsError::NoSuchAuthorization),
        "{after_its_time}"
    );
    assert_eq!(http.requests().len(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_refusal_of_the_provider_is_an_error_with_its_reason_and_writes_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(
        400,
        r#"{"error":"invalid_grant","error_description":"Bad Request"}"#,
    )]);
    let integrations = built_with(&pool, secrets.clone(), http);
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;

    let refused = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(
        matches!(
            &refused,
            IntegrationsError::ProviderRefused { status: 400, error: Some(word) }
                if word == "invalid_grant"
        ),
        "{refused}"
    );
    assert_eq!(
        refused.to_string(),
        "the provider refused with the status 400: invalid_grant"
    );
    assert!(connections(&pool).await.is_empty());
    assert!(secrets.writes().is_empty());
    // The note was taken: the code works once, so Anna clicks "Connect" again.
    assert_eq!(notes(&pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn an_answer_of_google_without_a_refresh_token_writes_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(
        200,
        r#"{"access_token":"ya29.a0","expires_in":3599,"scope":"openid"}"#,
    )]);
    let integrations = built_with(&pool, secrets.clone(), http);
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;

    let failed = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(
        matches!(failed, IntegrationsError::UnexpectedAnswer("refresh_token")),
        "{failed}"
    );
    // It names the field, not a value.
    assert_eq!(
        failed.to_string(),
        "the answer of the provider has no refresh_token"
    );
    assert!(connections(&pool).await.is_empty());
    assert!(secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_the_exchange_for_60_days_is_refused_nothing_is_written(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let refused =
        r#"{"error":{"message":"Invalid OAuth access token","type":"OAuthException","code":190}}"#;
    let http = MemoryHttp::answering([(200, INSTAGRAM_TOKENS), (400, refused)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let instagram = add(&integrations, APP, Provider::Instagram).await;
    let begun = started(&integrations, &instagram, ANNA, &[BASIC], &pool).await;

    let failed = finish(&integrations, APP, instagram.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(
        matches!(
            &failed,
            IntegrationsError::ProviderRefused { status: 400, error: Some(word) }
                if word == "OAuthException"
        ),
        "{failed}"
    );
    assert_eq!(http.requests().len(), 2);
    assert!(connections(&pool).await.is_empty());
    assert!(secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_the_provider_cannot_be_reached_finish_is_an_error_of_http(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    // No answer prepared: the request fails.
    let http = MemoryHttp::default();
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;

    let failed = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(matches!(failed, IntegrationsError::Http(_)), "{failed}");
    // Sent once, not again.
    assert_eq!(http.requests().len(), 1);
    assert!(connections(&pool).await.is_empty());
    assert!(secrets.writes().is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_a_secret_cannot_be_read_nothing_is_sent(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    // No client secret: `start` works, `finish` does not.
    let secrets = MemorySecrets::default()
        .with(APP, CLIENT_ID, CLIENT_ID_VALUE)
        .with(APP, REDIRECT_URI, REDIRECT_URI_VALUE);
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;

    let failed = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(matches!(failed, IntegrationsError::Secrets(_)), "{failed}");
    assert!(http.requests().is_empty());
    assert!(connections(&pool).await.is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_the_tokens_cannot_be_written_the_connection_stays_without_them_until_connected_again(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS), (200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets.clone(), http);
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    secrets.refuse_writes(true);

    let failed = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    // The connection first, then the tokens: never tokens without their connection.
    assert!(matches!(failed, IntegrationsError::Secrets(_)), "{failed}");
    let rows = connections(&pool).await;
    assert_eq!(rows.len(), 1);
    assert!(secrets.writes().is_empty());

    // Anna clicks "Connect" again: the same connection, now with its tokens.
    secrets.refuse_writes(false);
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    let connection = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap();
    assert_eq!(connection.id, rows[0].id);
    assert_eq!(connections(&pool).await.len(), 1);
    assert_eq!(secrets.writes().len(), 2);
}

#[sqlx::test(migrations = false)]
async fn a_provider_the_module_does_not_know_is_an_error_and_sends_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let http = MemoryHttp::answering([(200, GOOGLE_TOKENS)]);
    let integrations = built_with(&pool, secrets.clone(), http.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    let begun = started(&integrations, &google, ANNA, &[DRIVE], &pool).await;
    let reads_of_start = secrets.reads().len();
    sqlx::query("UPDATE zgm_integrations.oauth_clients SET provider = 'myspace' WHERE id = $1")
        .bind(google.id)
        .execute(&pool)
        .await
        .unwrap();

    let failed = finish(&integrations, APP, google.id, ANNA, &begun.state)
        .await
        .unwrap_err();

    assert!(
        matches!(&failed, IntegrationsError::UnknownProvider(word) if word == "myspace"),
        "{failed}"
    );
    assert_eq!(secrets.reads().len(), reads_of_start);
    assert!(http.requests().is_empty());
}
