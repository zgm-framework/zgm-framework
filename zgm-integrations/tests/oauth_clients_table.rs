//! What the table `zgm_integrations.oauth_clients` itself guarantees, checked with SQL by hand.

use sqlx::error::ErrorKind;
use sqlx::{AssertSqlSafe, PgPool};

/// Two tenants, as the plain UUIDs the table keeps: the application's own, under which lie the
/// clients every company shares, and another one.
const APP: &str = "019ab000-0000-7000-8000-000000000001";
const KOWALSKI: &str = "019ab000-0000-7000-8000-000000000002";

/// The columns a row must be given. The UUIDs of the three secrets are new ones in every row
/// written here, as the table does not check them.
const COLUMNS: &str =
    "tenant_id, provider, client_id_secret_id, client_secret_secret_id, redirect_uri_secret_id";

/// Writes a client of a tenant with SQL by hand.
async fn insert(pool: &PgPool, tenant_id: &str, provider: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1::uuid, $2, uuidv7(), uuidv7(), uuidv7())",
    )
    .bind(tenant_id)
    .bind(provider)
    .execute(pool)
    .await
    .map(|_| ())
}

/// How many rows the table has.
async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_clients")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn kind_of(error: &sqlx::Error) -> Option<ErrorKind> {
    error.as_database_error().map(|error| error.kind())
}

#[sqlx::test(migrations = false)]
async fn a_new_row_gets_a_uuid_v7_and_the_moment_of_its_statement_as_both_dates(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    // In a transaction that began earlier: the dates are the moment of the statement, not of
    // the start of the transaction.
    let mut transaction = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_sleep(0.01)")
        .execute(&mut *transaction)
        .await
        .unwrap();
    let (version, dated): (i32, bool) = sqlx::query_as(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1::uuid, 'google', uuidv7(), uuidv7(), uuidv7()) \
         RETURNING uuid_extract_version(id)::int, \
                   created_at = statement_timestamp() AND updated_at = created_at \
                   AND created_at > transaction_timestamp()",
    )
    .bind(APP)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    assert_eq!(version, 7);
    assert!(dated);
}

#[sqlx::test(migrations = false)]
async fn a_change_sets_updated_at_to_the_moment_of_the_change(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    let mut transaction = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1::uuid, 'google', uuidv7(), uuidv7(), uuidv7())",
    )
    .bind(APP)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query("SELECT pg_sleep(0.01)")
        .execute(&mut *transaction)
        .await
        .unwrap();
    // Whatever the statement says, and also later in the same transaction.
    let touched: bool = sqlx::query_scalar(
        "UPDATE zgm_integrations.oauth_clients SET provider = 'instagram', updated_at = '2000-01-01' \
         WHERE tenant_id = $1::uuid \
         RETURNING updated_at = statement_timestamp() AND updated_at > created_at",
    )
    .bind(APP)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    assert!(touched);
}

#[sqlx::test(migrations = false)]
async fn two_clients_of_one_tenant_with_the_same_provider_are_two_rows(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    // E.g. one Google client for Drive and another for Ads.
    insert(&pool, APP, "google").await.unwrap();
    insert(&pool, APP, "google").await.unwrap();

    assert_eq!(count(&pool).await, 2);
    let ids: i64 =
        sqlx::query_scalar("SELECT count(DISTINCT id) FROM zgm_integrations.oauth_clients")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(ids, 2);
}

#[sqlx::test(migrations = false)]
async fn the_same_provider_in_two_tenants_is_two_rows(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    insert(&pool, APP, "google").await.unwrap();
    insert(&pool, KOWALSKI, "google").await.unwrap();

    assert_eq!(count(&pool).await, 2);
}

#[sqlx::test(migrations = false)]
async fn a_row_without_a_tenant_a_provider_or_any_of_its_three_secrets_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    let full = [
        format!("'{APP}'"),
        "'google'".to_owned(),
        "uuidv7()".to_owned(),
        "uuidv7()".to_owned(),
        "uuidv7()".to_owned(),
    ];
    for missing in 0..full.len() {
        let mut values = full.clone();
        values[missing] = "NULL".to_owned();
        let values = values.join(", ");
        // Only the constants of this file go into the text.
        let refused = sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO zgm_integrations.oauth_clients ({COLUMNS}) VALUES ({values})"
        )))
        .execute(&pool)
        .await
        .unwrap_err();
        assert!(
            matches!(kind_of(&refused), Some(ErrorKind::NotNullViolation)),
            "{values}: {refused}"
        );
    }
    assert_eq!(count(&pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn the_clients_of_a_tenant_are_found_through_the_unique_index_that_starts_with_it(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();

    // Every index of the table, with its columns in their order: the primary key, and the pair
    // the notes of authorizations point to, which also serves the clients of one tenant.
    let indexes: Vec<(String, Vec<String>)> = sqlx::query_as(
        "SELECT c.relname::text, \
                array_agg(a.attname::text ORDER BY k.n) \
         FROM pg_index i \
         JOIN pg_class c ON c.oid = i.indexrelid \
         CROSS JOIN LATERAL unnest(i.indkey::int2[]) WITH ORDINALITY AS k(attnum, n) \
         JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum \
         WHERE i.indrelid = 'zgm_integrations.oauth_clients'::regclass \
         GROUP BY c.relname ORDER BY c.relname",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(
        indexes,
        [
            ("oauth_clients_pkey".to_owned(), vec!["id".to_owned()]),
            (
                "oauth_clients_tenant_id_id_unique".to_owned(),
                vec!["tenant_id".to_owned(), "id".to_owned()]
            ),
        ]
    );
}
