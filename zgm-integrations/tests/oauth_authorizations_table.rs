//! What the table `zgm_integrations.oauth_authorizations` itself guarantees, checked with SQL by
//! hand: the notes the module keeps while a person is at the consent screen of a provider.

use sqlx::error::ErrorKind;
use sqlx::{AssertSqlSafe, PgPool};
use uuid::Uuid;

/// Two tenants, as the plain UUIDs the tables keep.
const APP: &str = "019ab000-0000-7000-8000-000000000001";
const KOWALSKI: &str = "019ab000-0000-7000-8000-000000000002";

/// Anna, whose the connection will be, as the plain UUID the application gives.
const ANNA: &str = "019ab000-0000-7000-8000-0000000000aa";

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

/// Writes Anna's note through an integration, with a state, and gives its id.
async fn note(
    pool: &PgPool,
    tenant_id: &str,
    integration: Uuid,
    state: &str,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, pkce_verifier, scopes, expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, $4, 'q7Lm', \
                 '{https://www.googleapis.com/auth/drive.file}', \
                 statement_timestamp() + interval '10 minutes') \
         RETURNING id",
    )
    .bind(tenant_id)
    .bind(integration)
    .bind(ANNA)
    .bind(state)
    .fetch_one(pool)
    .await
}

async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM zgm_integrations.oauth_authorizations")
        .fetch_one(pool)
        .await
        .unwrap()
}

fn kind_of(error: &sqlx::Error) -> Option<ErrorKind> {
    error.as_database_error().map(|error| error.kind())
}

/// The columns of an index, in their order.
async fn columns_of_index(pool: &PgPool, index: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT a.attname::text FROM pg_index i \
         JOIN pg_class c ON c.oid = i.indexrelid \
         CROSS JOIN LATERAL unnest(i.indkey::int2[]) WITH ORDINALITY AS k(attnum, n) \
         JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum \
         WHERE c.relname = $1 ORDER BY k.n",
    )
    .bind(index)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn a_new_note_gets_a_number_and_the_moment_of_its_statement_as_both_dates(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let mut transaction = pool.begin().await.unwrap();
    sqlx::query("SELECT pg_sleep(0.01)")
        .execute(&mut *transaction)
        .await
        .unwrap();
    let (id, dated): (i64, bool) = sqlx::query_as(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, scopes, expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, 'Xk9f', '{}', statement_timestamp()) \
         RETURNING id, created_at = statement_timestamp() AND updated_at = created_at \
                   AND created_at > transaction_timestamp()",
    )
    .bind(APP)
    .bind(google)
    .bind(ANNA)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();

    assert!(id > 0);
    assert!(dated);
}

#[sqlx::test(migrations = false)]
async fn a_change_sets_updated_at_to_the_moment_of_the_change(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let mut transaction = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, scopes, expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, 'Xk9f', '{}', statement_timestamp())",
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
    let touched: bool = sqlx::query_scalar(
        "UPDATE zgm_integrations.oauth_authorizations SET scopes = '{x}', updated_at = '2000-01-01' \
         RETURNING updated_at = statement_timestamp() AND updated_at > created_at",
    )
    .fetch_one(&mut *transaction)
    .await
    .unwrap();

    assert!(touched);
}

#[sqlx::test(migrations = false)]
async fn two_notes_with_the_same_state_are_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    note(&pool, APP, google, "Xk9f").await.unwrap();
    let refused = note(&pool, APP, google, "Xk9f").await.unwrap_err();

    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::UniqueViolation)),
        "{refused}"
    );
    assert_eq!(count(&pool).await, 1);
}

#[sqlx::test(migrations = false)]
async fn a_note_of_an_integration_that_does_not_exist_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    let nowhere = Uuid::from_u128(0x019ab000_0000_7000_8000_0000000000ff);
    let refused = note(&pool, APP, nowhere, "Xk9f").await.unwrap_err();

    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::ForeignKeyViolation)),
        "{refused}"
    );
}

#[sqlx::test(migrations = false)]
async fn a_note_under_another_tenant_than_its_integration_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let of_the_app = integration(&pool, APP).await;

    // The integration of the application, but the note under Kowalski: a link across tenants.
    let refused = note(&pool, KOWALSKI, of_the_app, "Xk9f").await.unwrap_err();

    assert!(
        matches!(kind_of(&refused), Some(ErrorKind::ForeignKeyViolation)),
        "{refused}"
    );
    assert_eq!(count(&pool).await, 0);
}

#[sqlx::test(migrations = false)]
async fn deleting_an_integration_deletes_its_notes_and_only_them(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let drive = integration(&pool, APP).await;
    let ads = integration(&pool, APP).await;
    note(&pool, APP, drive, "Xk9f").await.unwrap();
    note(&pool, APP, ads, "Pq2w").await.unwrap();

    sqlx::query("DELETE FROM zgm_integrations.oauth_clients WHERE id = $1")
        .bind(drive)
        .execute(&pool)
        .await
        .unwrap();

    let left: Vec<String> =
        sqlx::query_scalar("SELECT state FROM zgm_integrations.oauth_authorizations")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(left, ["Pq2w"]);
}

#[sqlx::test(migrations = false)]
async fn a_note_without_a_pkce_verifier_is_kept_as_for_instagram(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let instagram = integration(&pool, APP).await;

    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, pkce_verifier, scopes, expires_at) \
         VALUES ($1::uuid, $2, $3::uuid, 'Xk9f', NULL, '{instagram_business_basic}', \
                 statement_timestamp())",
    )
    .bind(APP)
    .bind(instagram)
    .bind(ANNA)
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(count(&pool).await, 1);
}

#[sqlx::test(migrations = false)]
async fn a_note_without_any_of_its_required_values_is_refused(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();
    let google = integration(&pool, APP).await;

    let columns = "tenant_id, oauth_client_id, owner_id, state, scopes, expires_at";
    let full = [
        format!("'{APP}'"),
        format!("'{google}'"),
        format!("'{ANNA}'"),
        "'Xk9f'".to_owned(),
        "'{}'".to_owned(),
        "statement_timestamp()".to_owned(),
    ];
    for missing in 0..full.len() {
        let mut values = full.clone();
        values[missing] = "NULL".to_owned();
        let values = values.join(", ");
        // Only the constants of this file and a UUID the database made go into the text.
        let refused = sqlx::raw_sql(AssertSqlSafe(format!(
            "INSERT INTO zgm_integrations.oauth_authorizations ({columns}) VALUES ({values})"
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
async fn the_loop_finds_old_notes_and_a_deleted_integration_its_own_through_indexes(pool: PgPool) {
    zgm_integrations::migrate(&pool).await.unwrap();

    assert_eq!(
        columns_of_index(&pool, "oauth_authorizations_expires_at_idx").await,
        ["expires_at"]
    );
    assert_eq!(
        columns_of_index(&pool, "oauth_authorizations_client_idx").await,
        ["tenant_id", "oauth_client_id"]
    );
    assert_eq!(
        columns_of_index(&pool, "oauth_authorizations_state_unique").await,
        ["state"]
    );
}
