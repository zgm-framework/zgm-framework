//! All SQL of the module: plain functions, no trait and no state.

use std::time::Duration;

use sqlx::PgConnection;
use uuid::Uuid;

use crate::oauth_connection::OAuthConnection;
use crate::provider::{KeptAlive, Provider};

/// The UUIDs of the three secrets of a client in a module of credentials.
pub(crate) struct ClientSecrets {
    pub(crate) client_id: Uuid,
    pub(crate) client_secret: Uuid,
    pub(crate) redirect_uri: Uuid,
}

/// Writes a client of a tenant and gives its id, which the database makes.
pub(crate) async fn insert_client(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    provider: Provider,
    secrets: &ClientSecrets,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_clients \
         (tenant_id, provider, client_id_secret_id, client_secret_secret_id, \
          redirect_uri_secret_id) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id",
    )
    .bind(tenant_id)
    .bind(provider.as_str())
    .bind(secrets.client_id)
    .bind(secrets.client_secret)
    .bind(secrets.redirect_uri)
    .fetch_one(connection)
    .await
}

/// A client as its row is: the word of its provider and the UUIDs of its secrets.
pub(crate) struct ClientRow {
    pub(crate) provider: String,
    pub(crate) secrets: ClientSecrets,
}

/// The client of the tenant with the given id, or `None` when the tenant has none: a client of
/// another tenant is not found.
pub(crate) async fn select_client(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    id: Uuid,
) -> Result<Option<ClientRow>, sqlx::Error> {
    let row: Option<(String, Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT provider, client_id_secret_id, client_secret_secret_id, redirect_uri_secret_id \
         FROM zgm_integrations.oauth_clients \
         WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant_id)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(
        |(provider, client_id, client_secret, redirect_uri)| ClientRow {
            provider,
            secrets: ClientSecrets {
                client_id,
                client_secret,
                redirect_uri,
            },
        },
    ))
}

/// What a note of an authorization keeps, from `start` to `finish`.
pub(crate) struct NewAuthorization<'a> {
    pub(crate) tenant_id: Uuid,
    pub(crate) oauth_client_id: Uuid,
    pub(crate) owner_id: Uuid,
    pub(crate) state: &'a str,
    pub(crate) pkce_verifier: Option<&'a str>,
    pub(crate) scopes: &'a [String],
}

/// Writes a note of an authorization, whose time runs out `lifetime` after the moment of the
/// statement, by the clock of the database, the same clock the loop deletes by.
pub(crate) async fn insert_authorization(
    connection: &mut PgConnection,
    note: &NewAuthorization<'_>,
    lifetime: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO zgm_integrations.oauth_authorizations \
         (tenant_id, oauth_client_id, owner_id, state, pkce_verifier, scopes, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, statement_timestamp() + make_interval(secs => $7))",
    )
    .bind(note.tenant_id)
    .bind(note.oauth_client_id)
    .bind(note.owner_id)
    .bind(note.state)
    .bind(note.pkce_verifier)
    .bind(note.scopes)
    .bind(lifetime.as_secs_f64())
    .execute(connection)
    .await?;
    Ok(())
}

/// What `finish` takes from a note: the PKCE verifier, and the integration it was started
/// through.
pub(crate) struct TakenAuthorization {
    pub(crate) pkce_verifier: Option<String>,
    pub(crate) client: ClientRow,
}

/// Deletes the note with this state, when it is of this tenant, integration and owner and its
/// time has not run out, and gives its verifier with the integration; `None`, and nothing
/// deleted, otherwise. One statement, so a state is taken once, also by two calls at once.
pub(crate) async fn take_authorization(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    oauth_client_id: Uuid,
    owner_id: Uuid,
    state: &str,
) -> Result<Option<TakenAuthorization>, sqlx::Error> {
    let row: Option<(Option<String>, String, Uuid, Uuid, Uuid)> = sqlx::query_as(
        "WITH taken AS ( \
             DELETE FROM zgm_integrations.oauth_authorizations \
             WHERE state = $1 AND tenant_id = $2 AND oauth_client_id = $3 AND owner_id = $4 \
               AND expires_at > statement_timestamp() \
             RETURNING tenant_id, oauth_client_id, pkce_verifier) \
         SELECT taken.pkce_verifier, client.provider, client.client_id_secret_id, \
                client.client_secret_secret_id, client.redirect_uri_secret_id \
         FROM taken \
         JOIN zgm_integrations.oauth_clients AS client \
           ON client.tenant_id = taken.tenant_id AND client.id = taken.oauth_client_id",
    )
    .bind(state)
    .bind(tenant_id)
    .bind(oauth_client_id)
    .bind(owner_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(
        |(pkce_verifier, provider, client_id, client_secret, redirect_uri)| TakenAuthorization {
            pkce_verifier,
            client: ClientRow {
                provider,
                secrets: ClientSecrets {
                    client_id,
                    client_secret,
                    redirect_uri,
                },
            },
        },
    ))
}

/// What a connection keeps, as `finish` writes it.
pub(crate) struct NewConnection<'a> {
    pub(crate) tenant_id: Uuid,
    pub(crate) oauth_client_id: Uuid,
    pub(crate) owner_id: Uuid,
    pub(crate) scopes: &'a [String],
    /// How long the access token lives, from the moment of the statement.
    pub(crate) access_token_lifetime: Duration,
}

/// Writes the connection of an owner through an integration, or replaces the scopes and the
/// time of the access token of the one there is, and gives its id, the same for a connection
/// made again. `access_token_expires_at` is by the clock of the database.
pub(crate) async fn upsert_connection(
    connection: &mut PgConnection,
    new: &NewConnection<'_>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO zgm_integrations.oauth_connections \
         (tenant_id, oauth_client_id, owner_id, scopes, access_token_expires_at) \
         VALUES ($1, $2, $3, $4, statement_timestamp() + make_interval(secs => $5)) \
         ON CONFLICT ON CONSTRAINT oauth_connections_owner_unique \
         DO UPDATE SET scopes = EXCLUDED.scopes, \
                       access_token_expires_at = EXCLUDED.access_token_expires_at \
         RETURNING id",
    )
    .bind(new.tenant_id)
    .bind(new.oauth_client_id)
    .bind(new.owner_id)
    .bind(new.scopes)
    .bind(new.access_token_lifetime.as_secs_f64())
    .fetch_one(connection)
    .await
}

/// A connection as a call for its access token needs it: its id, its integration, and how long
/// its access token has left.
pub(crate) struct ConnectionRow {
    pub(crate) id: Uuid,
    pub(crate) client: ClientRow,
    /// The seconds until the access token runs out, by the clock of the database; below zero
    /// for one that has run out.
    pub(crate) seconds_left: f64,
}

/// The connection of an owner through an integration of the tenant, with its integration, or
/// `None` when there is none. No lock.
pub(crate) async fn select_connection(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    oauth_client_id: Uuid,
    owner_id: Uuid,
) -> Result<Option<ConnectionRow>, sqlx::Error> {
    let row: Option<(Uuid, String, Uuid, Uuid, Uuid, f64)> = sqlx::query_as(
        "SELECT oauth_connection.id, client.provider, client.client_id_secret_id, \
                client.client_secret_secret_id, client.redirect_uri_secret_id, \
                EXTRACT(EPOCH FROM oauth_connection.access_token_expires_at \
                                   - statement_timestamp())::float8 \
         FROM zgm_integrations.oauth_connections AS oauth_connection \
         JOIN zgm_integrations.oauth_clients AS client \
           ON client.tenant_id = oauth_connection.tenant_id \
          AND client.id = oauth_connection.oauth_client_id \
         WHERE oauth_connection.tenant_id = $1 AND oauth_connection.oauth_client_id = $2 \
           AND oauth_connection.owner_id = $3",
    )
    .bind(tenant_id)
    .bind(oauth_client_id)
    .bind(owner_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(
        |(id, provider, client_id, client_secret, redirect_uri, seconds_left)| ConnectionRow {
            id,
            client: ClientRow {
                provider,
                secrets: ClientSecrets {
                    client_id,
                    client_secret,
                    redirect_uri,
                },
            },
            seconds_left,
        },
    ))
}

/// Whether locking a connection waits for another transaction that holds it.
pub(crate) enum Waiting {
    /// Gives `None` at once when another transaction holds the connection.
    No,
    /// Waits until the other transaction ends.
    Yes,
}

/// Locks the connection with this id in the tenant until the end of the transaction, and gives
/// the seconds its access token has left, read once it is locked: after a wait, as the other
/// transaction left it. `None` when there is no such connection, or, without waiting, when
/// another transaction holds it.
pub(crate) async fn lock_connection(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    id: Uuid,
    waiting: Waiting,
) -> Result<Option<f64>, sqlx::Error> {
    let sql = match waiting {
        Waiting::No => {
            "SELECT EXTRACT(EPOCH FROM access_token_expires_at - statement_timestamp())::float8 \
             FROM zgm_integrations.oauth_connections \
             WHERE tenant_id = $1 AND id = $2 \
             FOR UPDATE SKIP LOCKED"
        }
        Waiting::Yes => {
            "SELECT EXTRACT(EPOCH FROM access_token_expires_at - statement_timestamp())::float8 \
             FROM zgm_integrations.oauth_connections \
             WHERE tenant_id = $1 AND id = $2 \
             FOR UPDATE"
        }
    };
    sqlx::query_scalar(sql)
        .bind(tenant_id)
        .bind(id)
        .fetch_optional(connection)
        .await
}

/// Locks the connection of an owner through an integration of the tenant until the end of the
/// transaction, waiting for another transaction that holds it, e.g. one that refreshes its
/// token, and gives its id and the word of its provider; `None` when there is none.
pub(crate) async fn lock_connection_of_owner(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    oauth_client_id: Uuid,
    owner_id: Uuid,
) -> Result<Option<(Uuid, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT oauth_connection.id, client.provider \
         FROM zgm_integrations.oauth_connections AS oauth_connection \
         JOIN zgm_integrations.oauth_clients AS client \
           ON client.tenant_id = oauth_connection.tenant_id \
          AND client.id = oauth_connection.oauth_client_id \
         WHERE oauth_connection.tenant_id = $1 AND oauth_connection.oauth_client_id = $2 \
           AND oauth_connection.owner_id = $3 \
         FOR UPDATE OF oauth_connection",
    )
    .bind(tenant_id)
    .bind(oauth_client_id)
    .bind(owner_id)
    .fetch_optional(connection)
    .await
}

/// Deletes the connection with this id in the tenant.
pub(crate) async fn delete_connection(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM zgm_integrations.oauth_connections WHERE tenant_id = $1 AND id = $2")
        .bind(tenant_id)
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

/// Sets the time of the access token of a connection: `lifetime` from now, by the clock of the
/// database.
pub(crate) async fn set_access_token_lifetime(
    connection: &mut PgConnection,
    tenant_id: Uuid,
    id: Uuid,
    lifetime: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE zgm_integrations.oauth_connections \
         SET access_token_expires_at = statement_timestamp() + make_interval(secs => $3) \
         WHERE tenant_id = $1 AND id = $2",
    )
    .bind(tenant_id)
    .bind(id)
    .bind(lifetime.as_secs_f64())
    .execute(connection)
    .await?;
    Ok(())
}

/// A connection the loop of background jobs refreshes: the row as a call for its token reads
/// it, and the connection as the application knows it, to name it in an error.
pub(crate) struct ConnectionToKeepAlive {
    pub(crate) row: ConnectionRow,
    pub(crate) connection: OAuthConnection,
}

/// At most `limit` connections of a provider, in every tenant, whose access token ran out a time
/// ago within the window, by the clock of the database, in the order of their ids, after the id
/// `after` when it is given, so that a pass takes each once. No lock.
pub(crate) async fn select_connections_to_keep_alive(
    connection: &mut PgConnection,
    provider: Provider,
    window: &KeptAlive,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Vec<ConnectionToKeepAlive>, sqlx::Error> {
    type Row = (Uuid, Uuid, Uuid, Uuid, Vec<String>, Uuid, Uuid, Uuid, f64);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT oauth_connection.id, oauth_connection.tenant_id, \
                oauth_connection.oauth_client_id, oauth_connection.owner_id, \
                oauth_connection.scopes, client.client_id_secret_id, \
                client.client_secret_secret_id, client.redirect_uri_secret_id, \
                EXTRACT(EPOCH FROM oauth_connection.access_token_expires_at \
                                   - statement_timestamp())::float8 \
         FROM zgm_integrations.oauth_connections AS oauth_connection \
         JOIN zgm_integrations.oauth_clients AS client \
           ON client.tenant_id = oauth_connection.tenant_id \
          AND client.id = oauth_connection.oauth_client_id \
         WHERE client.provider = $1 \
           AND statement_timestamp() \
               >= oauth_connection.access_token_expires_at + make_interval(secs => $2) \
           AND statement_timestamp() \
               < oauth_connection.access_token_expires_at + make_interval(secs => $3) \
           AND ($4::uuid IS NULL OR oauth_connection.id > $4) \
         ORDER BY oauth_connection.id \
         LIMIT $5",
    )
    .bind(provider.as_str())
    .bind(window.from_seconds as f64)
    .bind(window.until_seconds as f64)
    .bind(after)
    .bind(limit)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                tenant_id,
                integration_id,
                owner_id,
                scopes,
                client_id,
                client_secret,
                redirect_uri,
                seconds_left,
            )| ConnectionToKeepAlive {
                row: ConnectionRow {
                    id,
                    client: ClientRow {
                        provider: provider.as_str().to_owned(),
                        secrets: ClientSecrets {
                            client_id,
                            client_secret,
                            redirect_uri,
                        },
                    },
                    seconds_left,
                },
                connection: OAuthConnection {
                    id,
                    tenant_id,
                    integration_id,
                    owner_id,
                    scopes,
                },
            },
        )
        .collect())
}

/// Deletes at most `limit` notes of authorizations whose time has run out, by the clock of the
/// database, in every tenant, and says how many. The oldest first, along the index of
/// `expires_at`; notes another copy of the application holds are skipped, as in `zgm-iam`.
pub(crate) async fn delete_expired_authorizations(
    connection: &mut PgConnection,
    limit: i64,
) -> Result<u64, sqlx::Error> {
    let deleted = sqlx::query(
        "DELETE FROM zgm_integrations.oauth_authorizations \
         WHERE ctid = ANY(ARRAY( \
             SELECT ctid FROM zgm_integrations.oauth_authorizations \
             WHERE expires_at <= statement_timestamp() \
             ORDER BY expires_at \
             LIMIT $1 \
             FOR UPDATE SKIP LOCKED))",
    )
    .bind(limit)
    .execute(connection)
    .await?;
    Ok(deleted.rows_affected())
}
