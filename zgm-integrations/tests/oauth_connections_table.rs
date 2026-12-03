//! What the table `zgm_integrations.oauth_connections` itself guarantees, checked with SQL by
//! hand: the connections of people with providers.

use sqlx::error::ErrorKind;
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

/// Two tenants, as the plain UUIDs the tables keep.
const APP: &str = "019ab000-0000-7000-8000-000000000001";
const KOWALSKI: &str = "019ab000-0000-7000-8000-000000000002";

/// Two owners the application gives, e.g. Anna and Jan.
const ANNA: &str = "019ab000-0000-7000-8000-0000000000aa";
const JAN: &str = "019ab000-0000-7000-8000-0000000000bb";

/// Writes an integration (an OAuth client) of a tenant with SQL by hand and gives its id.
async fn integration(pool: &PgPool, tenant_id: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1::uuid, 'google', uuidv7(), uuidv7(), uuidv7()) \
         RETURNING id",
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Writes a connection of an owner through an integration and gives its id.
async fn connection(
    pool: &PgPool,
    tenant_id: &str,
    integration: Uuid,
    owner_id: &str,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_connections \
         (tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, '{https://www.googleapis.com/auth/drive.file}', \
                 statement_timestamp() + interval '1 hour') \
         RETURNING id",
    )
    .bind(tenant_id)
    .bind(integration)
    .bind(owner_id)
    .fetch_one(pool)
    .await
}

async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_connections")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn kind_of(error: &sqlx::Error) -> Option<ErrorKind> {
    error.as_database_error().map(|error| error.kind())
}

/// The indexes of the table, each with its columns in their order.
async fn indexes(pool: &PgPool) -> Vec<(String, Vec<String>)> {
    sqlx::query_as(
        "SELECT c.relname::text, array_agg(a.attname::text ORDER BY k.n) \
         FROM pg_index i \
         JOIN pg_class c ON c.oid = i.indexrelid \
         CROSS JOIN LATERAL unnest(i.indkey::int2[]) WITH ORDINALITY AS k(attnum, n) \
         JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum \
         WHERE i.indrelid = 'zgm_integrations.oauth_connections'::regclass \
         GROUP BY c.relname ORDER BY c.relname",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_new_connection_gets_a_uuid_v7_and_the_moment_of_its_statement_as_both_dates(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let mut transaction = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_sleep(0.01)")
        .execute(&mut *transaction)
        .await
        .unwrap();
    let (id, dated): (Uuid, bool) = sqlx::query_as(
        "INSERT INTO zgm_integrations.oauth_connections \
         (tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, '{}', statement_timestamp()) \
         RETURNING id, created_at = statement_timestamp() AND updated_at = created_at \
                   AND created_at > transaction_timestamp()",
    )
    .bind(APP)
    .bind(google)
    .bind(ANNA)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();

    assert_eq!(id.get_version_num(), 7);
    assert!(dated);
}

#[sqlx::test(migrations = false)]
async fn a_change_sets_updated_at_to_the_moment_of_the_change(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let mut transaction = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_connections \
         (tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, '{}', statement_timestamp())",
    )
    .bind(APP)
    .bind(google)
    .bind(ANNA)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query("SELECT pg_sleep(0.01)")
        .execute(&mut *transaction)
        .await
        .unwrap();
    // As a refresh does: a new time of the access token.
    let touched: bool = sqlx::query_scalar(
        "UPDATE zgm_integrations.oauth_connections \
         SET access_token_expires_at = statement_timestamp() + interval '1 hour', \
             updated_at = '2000-01-01' \
         RETURNING updated_at = statement_timestamp() AND updated_at > created_at",
    )
    .fetch_one(&mut *transaction)
    .await
    .unwrap();

    assert!(touched);
}

#[sqlx::test(migrations = false)]
async fn an_owner_has_one_connection_through_an_integration(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let drive = integration(&pool, APP).await;
    let ads = integration(&pool, APP).await;

    connection(&pool, APP, drive, ANNA).await.unwrap();
    // Anna again through the same integration: refused.
    let refused = connection(&pool, APP, drive, ANNA).await.unwrap_err();
    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::UniqueViolation)),
        "{refused}"
    );
    // Jan through it, and Anna through another integration: allowed.
    connection(&pool, APP, drive, JAN).await.unwrap();
    connection(&pool, APP, ads, ANNA).await.unwrap();

    assert_eq!(count(&pool).await, 3);
}

#[sqlx::test(migrations = false)]
async fn a_connection_of_an_integration_that_does_not_exist_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    let nowhere = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000ff);
    let refused = connection(&pool, APP, nowhere, ANNA).await.unwrap_err();

    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::ForeignKeyViolation)),
        "{refused}"
    );
}

#[sqlx::test(migrations = false)]
async fn a_connection_under_another_tenant_than_its_integration_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let of_the_app = integration(&pool, APP).await;

    // The integration of the application, but the connection under Kowalski: a link across
    // tenants.
    let refused = connection(&pool, KOWALSKI, of_the_app, ANNA)
        .await
        .unwrap_err();

    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::ForeignKeyViolation)),
        "{refused}"
    );
    assert_eq!(count(&pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn an_integration_with_a_connection_is_not_deleted_and_one_without_is(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let drive = integration(&pool, APP).await;
    let ads = integration(&pool, APP).await;
    connection(&pool, APP, drive, ANNA).await.unwrap();

    let refused = sqlx::query("DELETE FROM zgm_integrations.oauth_clients WHERE id = $1")
        .bind(drive)
        .execute(&pool)
        .await
        .unwrap_err();
    // `RESTRICT` has a code of its own, restrict_violation, not that of a foreign key.
    let refused = refused.as_database_error().unwrap();
    assert_eq!(refused.code().as_deref(), Some("23001"), "{refused}");
    assert_eq!(refused.constraint(), Some("oauth_connections_client_fkey"));
    assert_eq!(count(&pool).await, 1);

    let deleted = sqlx::query("DELETE FROM zgm_integrations.oauth_clients WHERE id = $1")
        .bind(ads)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);
}

#[sqlx::test(migrations = false)]
async fn a_connection_without_any_of_its_required_values_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let columns = "tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at";
    let full = [
        format!("'{APP}'"),
        format!("'{google}'"),
        format!("'{ANNA}'"),
        "'{}'".to_owned(),
        "statement_timestamp()".to_owned(),
    ];
    for missing in 0..full.len() {
        let mut values = full.clone();
        values[missing] = "NULL".to_owned();
        let values = values.join(", ");
        // Only the constants of this file and a UUID the database made go into the text.
        let refused = sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO zgm_integrations.oauth_connections ({columns}) VALUES ({values})"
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
async fn the_indexes_are_the_primary_key_and_the_owner_unique_that_starts_with_the_integration(
    pool: PgPool,
) {
    zgm_integrations::migrate(&pool).await.unwrap();

    let expected = [
        (
            "oauth_connections_owner_unique",
            &["tenant_id", "oauth_client_id", "owner_id"][..],
        ),
        ("oauth_connections_pkey", &["id"][..]),
    ]
    .map(|(name, columns)| {
        (
            name.to_owned(),
            columns.iter().map(|column| column.to_string()).collect(),
        )
    });
    assert_eq!(indexes(&pool).await, expected);
}
