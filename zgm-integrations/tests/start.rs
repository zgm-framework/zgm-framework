//! `start`: a note of an authorization and the link to the consent screen of the provider.

mod common;

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{Integrations, IntegrationsError, OAuthClient, Provider};

use common::{MemorySecrets, built};

/// Two tenants: the application's own, under which lie the integrations every company shares,
/// and another one.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// Anna, whose the connection will be, as the plain UUID the application gives.
const ANNA: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000aa);

/// The UUIDs of the three secrets of the application's integration, and the values the
/// secrets in memory give for two of them; the client secret is not read by `start`.
const CLIENT_ID: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000a1);
const CLIENT_SECRET: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000b2);
const REDIRECT_URI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000c3);
const CLIENT_ID_VALUE: &str = "123-abc.apps.googleusercontent.com";
const REDIRECT_URI_VALUE: &str = "https://leads.run/integrations/callback";

const DRIVE: &str = "https://www.googleapis.com/auth/drive.file";
const CALENDAR: &str = "https://www.googleapis.com/auth/calendar.readonly";

/// The secrets of the application's integration, under the tenant of the application.
fn secrets_of_the_app() -> MemorySecrets {
    MemorySecrets::default()
        .with(APP, CLIENT_ID, CLIENT_ID_VALUE)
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

/// A link taken apart: the address before the query, and the parameters of the query, decoded.
fn parts_of(link: &str) -> (String, BTreeMap<String, String>) {
    let url = url::Url::parse(link).unwrap();
    let address = format!(
        "{}://{}{}",
        url.scheme(),
        url.host_str().unwrap(),
        url.path()
    );
    let mut parameters = BTreeMap::new();
    for (name, value) in url.query_pairs() {
        let before = parameters.insert(name.into_owned(), value.into_owned());
        assert_eq!(before, None, "a parameter twice in {link}");
    }
    (address, parameters)
}

/// A note as its row is, read with SQL by hand.
#[derive(Debug, sqlx::FromRow)]
struct Note {
    tenant_id: Uuid,
    oauth_client_id: Uuid,
    owner_id: Uuid,
    state: String,
    pkce_verifier: Option<String>,
    scopes: Vec<String>,
    /// Whether `expires_at` is ten minutes after `created_at`.
    lives_ten_minutes: bool,
}

async fn notes(pool: &PgPool) -> Vec<Note> {
    sqlx::query_as(
        "SELECT tenant_id, oauth_client_id, owner_id, state, pkce_verifier, scopes, \
                expires_at = created_at + interval '10 minutes' AS lives_ten_minutes \
         FROM zgm_integrations.oauth_authorizations ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Whether a text is 43 characters of the URL-safe alphabet of base64, as 32 random bytes are.
fn is_32_random_bytes(text: &str) -> bool {
    text.len() == 43
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[sqlx::test(migrations = false)]
async fn start_writes_a_note_and_gives_the_link_to_the_consent_screen_of_google(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let integrations = built(&pool, secrets.clone());
    let google = add(&integrations, APP, Provider::Google).await;

    let link = integrations
        .tenant_id(APP)
        .integration_id(google.id)
        .start()
        .owner_id(ANNA)
        .scopes([DRIVE, CALENDAR])
        .call()
        .await
        .unwrap();

    let notes = notes(&pool).await;
    assert_eq!(notes.len(), 1);
    let note = &notes[0];
    assert_eq!(
        (note.tenant_id, note.oauth_client_id, note.owner_id),
        (APP, google.id, ANNA)
    );
    assert_eq!(note.scopes, [DRIVE, CALENDAR]);
    assert!(note.lives_ten_minutes);
    assert!(is_32_random_bytes(&note.state), "{}", note.state);
    let verifier = note.pkce_verifier.as_deref().unwrap();
    assert!(is_32_random_bytes(verifier), "{verifier}");

    let (address, parameters) = parts_of(&link);
    assert_eq!(address, "https://accounts.google.com/o/oauth2/v2/auth");
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let expected: BTreeMap<String, String> = [
        ("client_id", CLIENT_ID_VALUE),
        ("redirect_uri", REDIRECT_URI_VALUE),
        ("response_type", "code"),
        ("scope", &format!("{DRIVE} {CALENDAR}")),
        ("state", &note.state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    assert_eq!(parameters, expected);

    // The client id and the redirect URI, under the tenant of the integration; not the secret.
    assert_eq!(secrets.reads(), [(APP, CLIENT_ID), (APP, REDIRECT_URI)]);
}

#[sqlx::test(migrations = false)]
async fn instagram_joins_the_scopes_with_a_comma_and_keeps_no_verifier(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, secrets_of_the_app());
    let instagram = add(&integrations, APP, Provider::Instagram).await;

    let link = integrations
        .tenant_id(APP)
        .integration_id(instagram.id)
        .start()
        .owner_id(ANNA)
        .scopes([
            "instagram_business_basic",
            "instagram_business_content_publish",
        ])
        .call()
        .await
        .unwrap();

    let notes = notes(&pool).await;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].pkce_verifier, None);
    let (address, parameters) = parts_of(&link);
    assert_eq!(address, "https://www.instagram.com/oauth/authorize");
    let names: Vec<&str> = parameters.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "client_id",
            "redirect_uri",
            "response_type",
            "scope",
            "state"
        ]
    );
    assert_eq!(
        parameters["scope"],
        "instagram_business_basic,instagram_business_content_publish"
    );
    assert_eq!(parameters["state"], notes[0].state);
}

#[sqlx::test(migrations = false)]
async fn every_start_has_a_state_and_a_verifier_of_its_own(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, secrets_of_the_app());
    let google = add(&integrations, APP, Provider::Google).await;
    let in_google = integrations.tenant_id(APP).integration_id(google.id);

    // Anna clicks "Connect Google" twice, e.g. in two tabs.
    for _ in 0..2 {
        in_google
            .start()
            .owner_id(ANNA)
            .scopes([DRIVE])
            .call()
            .await
            .unwrap();
    }

    let notes = notes(&pool).await;
    assert_eq!(notes.len(), 2);
    assert_ne!(notes[0].state, notes[1].state);
    assert_ne!(notes[0].pkce_verifier, notes[1].pkce_verifier);
}

#[sqlx::test(migrations = false)]
async fn start_without_scopes_is_refused_and_reads_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let integrations = built(&pool, secrets.clone());
    let google = add(&integrations, APP, Provider::Google).await;

    let refused = integrations
        .tenant_id(APP)
        .integration_id(google.id)
        .start()
        .owner_id(ANNA)
        .scopes(Vec::<String>::new())
        .call()
        .await
        .unwrap_err();

    assert!(matches!(refused, IntegrationsError::NoScopes), "{refused}");
    assert!(notes(&pool).await.is_empty());
    assert!(secrets.reads().is_empty());
}

#[sqlx::test(migrations = false)]
async fn start_on_an_integration_the_tenant_does_not_have_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let integrations = built(&pool, secrets.clone());
    let of_the_app = add(&integrations, APP, Provider::Google).await;
    let nowhere = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000ff);

    // One that does not exist, and the application's, asked for under Kowalski.
    for (tenant_id, integration_id) in [(APP, nowhere), (KOWALSKI, of_the_app.id)] {
        let refused = integrations
            .tenant_id(tenant_id)
            .integration_id(integration_id)
            .start()
            .owner_id(ANNA)
            .scopes([DRIVE])
            .call()
            .await
            .unwrap_err();
        assert!(
            matches!(refused, IntegrationsError::NoSuchIntegration),
            "{refused}"
        );
    }
    assert!(notes(&pool).await.is_empty());
    assert!(secrets.reads().is_empty());
}

#[sqlx::test(migrations = false)]
async fn when_a_secret_cannot_be_read_start_writes_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    // The client id is there, the redirect URI is not.
    let secrets = MemorySecrets::default().with(APP, CLIENT_ID, CLIENT_ID_VALUE);
    let integrations = built(&pool, secrets);
    let google = add(&integrations, APP, Provider::Google).await;

    let failed = integrations
        .tenant_id(APP)
        .integration_id(google.id)
        .start()
        .owner_id(ANNA)
        .scopes([DRIVE])
        .call()
        .await
        .unwrap_err();

    assert!(matches!(failed, IntegrationsError::Secrets(_)), "{failed}");
    assert!(notes(&pool).await.is_empty());
}

#[sqlx::test(migrations = false)]
async fn a_provider_the_module_does_not_know_is_an_error_and_reads_nothing(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let secrets = secrets_of_the_app();
    let integrations = built(&pool, secrets.clone());
    let google = add(&integrations, APP, Provider::Google).await;
    sqlx::query("UPDATE zgm_integrations.oauth_clients SET provider = 'myspace' WHERE id = $1")
        .bind(google.id)
        .execute(&pool)
        .await
        .unwrap();

    let failed = integrations
        .tenant_id(APP)
        .integration_id(google.id)
        .start()
        .owner_id(ANNA)
        .scopes([DRIVE])
        .call()
        .await
        .unwrap_err();

    assert!(
        matches!(&failed, IntegrationsError::UnknownProvider(word) if word == "myspace"),
        "{failed}"
    );
    assert!(notes(&pool).await.is_empty());
    assert!(secrets.reads().is_empty());
}

#[sqlx::test(migrations = false)]
async fn without_the_tables_start_is_an_error_of_the_database(pool: PgPool) {
    // No migrate: the tables do not exist.
    let integrations = built(&pool, secrets_of_the_app());

    let failed = integrations
        .tenant_id(APP)
        .integration_id(Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000ff))
        .start()
        .owner_id(ANNA)
        .scopes([DRIVE])
        .call()
        .await
        .unwrap_err();

    assert!(matches!(failed, IntegrationsError::Database(_)), "{failed}");
}
