//! `add_client`: an OAuth client of a tenant, with the UUIDs of its three secrets.

mod common;

use sqlx::PgPool;
use uuid::Uuid;
use zgm_integrations::{Integrations, IntegrationsError, OAuthClient, Provider};

use common::{MemorySecrets, built};

/// Two tenants: the application's own, under which lie the clients every company shares, and
/// another one.
const APP: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000001);
const KOWALSKI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_000000000002);

/// The UUIDs of three secrets in a module of credentials: the client id, the client secret and
/// the redirect URI of the application's Google client. No module of credentials exists in
/// these tests: `add_client` does not ask one.
const CLIENT_ID: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000a1);
const CLIENT_SECRET: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000b2);
const REDIRECT_URI: Uuid = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000c3);

/// A row of the table, read with SQL by hand.
#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Row {
    tenant_id: Uuid,
    provider: String,
    client_id_secret_id: Uuid,
    client_secret_secret_id: Uuid,
    redirect_uri_secret_id: Uuid,
}

async fn row(pool: &PgPool, id: Uuid) -> Row {
    sqlx::query_as(
        "SELECT tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
                redirect_uri_secret_id \
         FROM zgm_integrations.oauth_clients WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_clients")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn add_google(integrations: &Integrations, tenant_id: Uuid) -> OAuthClient {
    integrations
        .tenant_id(tenant_id)
        .add_client(Provider::Google)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn add_client_writes_one_row_of_the_tenant_and_gives_the_client_with_its_id(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, MemorySecrets::default());

    let google = add_google(&integrations, APP).await;

    assert_eq!(
        google,
        OAuthClient {
            id: google.id,
            tenant_id: APP,
            provider: Provider::Google,
            client_id_secret_id: CLIENT_ID,
            client_secret_secret_id: CLIENT_SECRET,
            redirect_uri_secret_id: REDIRECT_URI,
        }
    );
    assert_eq!(google.id.get_version_num(), 7);
    assert_eq!(
        row(&pool, google.id).await,
        Row {
            tenant_id: APP,
            provider: "google".to_owned(),
            client_id_secret_id: CLIENT_ID,
            client_secret_secret_id: CLIENT_SECRET,
            redirect_uri_secret_id: REDIRECT_URI,
        }
    );
    assert_eq!(count(&pool).await, 1);
}

#[sqlx::test(migrations = false)]
async fn instagram_is_written_as_instagram(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, MemorySecrets::default());

    let instagram = integrations
        .tenant_id(APP)
        .add_client(Provider::Instagram)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap();

    assert_eq!(instagram.provider, Provider::Instagram);
    assert_eq!(row(&pool, instagram.id).await.provider, "instagram");
}

#[sqlx::test(migrations = false)]
async fn a_second_client_of_the_same_provider_in_a_tenant_is_a_client_of_its_own(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, MemorySecrets::default());

    // E.g. one Google client for Drive and another for Ads.
    let drive = add_google(&integrations, APP).await;
    let ads = add_google(&integrations, APP).await;

    assert_ne!(drive.id, ads.id);
    assert_eq!(count(&pool).await, 2);
}

#[sqlx::test(migrations = false)]
async fn a_client_lies_under_the_tenant_it_was_added_in(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let integrations = built(&pool, MemorySecrets::default());

    let of_the_app = add_google(&integrations, APP).await;
    let of_kowalski = add_google(&integrations, KOWALSKI).await;

    assert_eq!(of_the_app.tenant_id, APP);
    assert_eq!(row(&pool, of_the_app.id).await.tenant_id, APP);
    assert_eq!(of_kowalski.tenant_id, KOWALSKI);
    assert_eq!(row(&pool, of_kowalski.id).await.tenant_id, KOWALSKI);
}

#[sqlx::test(migrations = false)]
async fn without_the_tables_add_client_is_an_error_of_the_database(pool: PgPool) {
    // No migrate: the table does not exist.
    let integrations = built(&pool, MemorySecrets::default());

    let failed = integrations
        .tenant_id(APP)
        .add_client(Provider::Google)
        .client_id_secret_id(CLIENT_ID)
        .client_secret_secret_id(CLIENT_SECRET)
        .redirect_uri_secret_id(REDIRECT_URI)
        .call()
        .await
        .unwrap_err();

    assert!(
        matches!(failed, IntegrationsError::Database(_)),
        "{failed:?}"
    );
}
