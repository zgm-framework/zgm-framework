# ADR-0009: The trait `Secrets`, given once to the builder, has four general functions: the value of the secret with a UUID in a tenant, the writing and the reading of a machine secret at its address, and the deleting of the machine secrets of an owner

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/secrets.rs`, `Secrets`, `SecretsError`, `IntegrationsError::Secrets`, `Integrations::builder`, `tests/common/mod.rs`)

## Context

- **The module reaches the module of credentials through a narrow trait** the application implements ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **An integration keeps the UUIDs of three secrets:** its client id, its client secret and its redirect URI ([ADR-0002](0002-the-oauth-clients-table.md)). `start` needs two of them, the client id and the redirect URI, and `finish` all three.
- **`zgm-credentials` cannot yet read a secret by its UUID;** it is to learn to ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **The tokens of a connection lie in the module of credentials as machine secrets, with the connection as their owner** ([ADR-0001](0001-credentials-kept-by-another-module.md), [ADR-0011](0011-the-oauth-connections-table.md)): in `zgm-credentials` a machine secret has the address `tenant_id`, `owner_type`, `owner_id`, `name`, e.g. `app | oauth_connection | 9b1c… | access_token`, and `write_machine_secret` creates it or overwrites its value, and `read_machine_secret` gives it. `finish` writes them ([ADR-0013](0013-finish.md)), `access_token` reads them and writes them again after a refresh ([ADR-0014](0014-access-token.md)), and `disconnect` deletes them, as `delete_machine_secrets_of_owner` does ([ADR-0016](0016-disconnect.md)).
- **In `zgm-iam` the traits the application gives, `Cipher` and `TenantSettings`, are given once to the builder,** have `async` functions through `async-trait`, and an error of their own that wraps the implementation's.

## Options considered

**How the trait reads the values of an integration:**

| Option | Pros | Cons |
|---|---|---|
| **A. One general function: the value of the secret with this UUID in this tenant,** e.g. `read_secret(app_id, a1…)` gives `123-abc.apps.googleusercontent.com` | the bridge knows nothing of integrations, and is one call to what the module of credentials is to learn | `start` calls it twice and `finish` three times |
| **B. A function for an integration: `client(tenant_id, a1…, b2…, c3…)` gives the three values at once** | one call | the bridge knows what an integration is; `start` gets a secret it does not need |

**How the trait writes the tokens of a connection:**

| Option | Pros | Cons |
|---|---|---|
| **A. One general function, with the whole address of the secret given by the module:** `write_secret(app_id, "oauth_connection", 9b1c…, "access_token", "ya29…")` | the names of the secrets are in one place, the module, which reads them later; the bridge is one call to `write_machine_secret` and knows nothing of tokens | `finish` calls it twice for Google; if the second write fails, the first stays |
| **B. A function for the tokens: `write_tokens(app_id, 9b1c…, "ya29…", Some("1//0g…"))`** | the bridge could write both in one transaction of the module of credentials | every application writes the names `oauth_connection`, `access_token` and `refresh_token` in its bridge, and may get them wrong |

## Decision

**Reading: A** (decided by the maintainer on 2026-11-28: "rather one general"; on where it is given, asked "but that will be given to the builder of integrations, not to concrete actions, right?", and confirmed; on the whole shape of `start`, with the trait, "ok, it is ok"). **Writing: A** (decided by the maintainer on 2026-12-02: "well then A", after not seeing the difference at first, and asking whether `oauth_connection` is a scope, what `access_token` is, what the owner is and what its column is called; shown the two tables side by side and the bridge in both options). **Reading the tokens** as writing them, at the same address, chosen by Claude in the shape of `access_token` the maintainer accepted on 2026-12-03 ("ok"), and **deleting them** all of one owner at once, in the shape of `disconnect`, accepted the same day ("ok").

```rust
#[async_trait]
pub trait Secrets: Send + Sync + 'static {
    async fn read_secret(&self, tenant_id: Uuid, secret_id: Uuid) -> Result<String, SecretsError>;

    async fn write_secret(
        &self,
        tenant_id: Uuid,
        owner_type: &str,   // always "oauth_connection"
        owner_id: Uuid,     // the id of the connection, e.g. 9b1c…
        name: &str,         // "access_token" or "refresh_token"
        value: &str,
    ) -> Result<(), SecretsError>;

    async fn read_secret_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,   // the same address as in write_secret
        owner_id: Uuid,
        name: &str,
    ) -> Result<String, SecretsError>;

    async fn delete_secrets_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,   // "oauth_connection"
        owner_id: Uuid,     // every secret of the connection, e.g. 9b1c…
    ) -> Result<(), SecretsError>;
}

let integrations = Integrations::builder()
    .pool(pool)
    .secrets(AppSecrets(credentials))   // the application's bridge, e.g. to zgm-credentials
    .http(AppHttp(http_client))         // ADR-0012
    .run_jobs_in_background(|error: JobError| eprintln!("{}: {}", error.job, error.error))
    .build();
```

- **`.secrets(…)` is a required builder step,** as the loop is; without it the code does not compile.
- **The name is `Secrets`, not `Credentials`,** so that it does not clash with `zgm_credentials::Credentials` in the application's bridge, as `TenantSettings` in `zgm-iam` does not clash with `zgm_settings::Settings`.
- **The functions get the tenant and the address of a secret only,** not what it is for; the value is text.
- **`write_secret` creates the secret or overwrites its value,** as `write_machine_secret` of `zgm-credentials` does, so a connection made again, or a token refreshed, writes its new tokens at the same addresses; **`read_secret_of_owner` gives what was written last there,** as `read_machine_secret` does; **`delete_secrets_of_owner` deletes every secret of the owner,** and an owner with none is no error.
- **`SecretsError` wraps the implementation's error,** as `CipherError` in `zgm-iam`, and comes to the caller as `IntegrationsError::Secrets`.
- **`Integrations` does not print its secrets in `Debug`.**

## Why

- **General functions:** the bridge stays one call to the module of credentials for each, and the module asks only for the secrets it needs at each moment, and names those it writes itself.
- **Two writes and no transaction:** a write that fails after another leaves that one; the next connection overwrites it ([ADR-0013](0013-finish.md)).
- **Given to the builder:** the functions of the module take only what is theirs, e.g. `start` an owner and scopes.
- **Checked by tests:** every test builds the module with secrets kept in memory, which remember every read and write, as `zgm-credentials` cannot read by a UUID yet; `start` reads the client id and the redirect URI in the tenant of the integration, and not the client secret; `finish` reads all three, and writes `access_token` and `refresh_token` of Google, or only `access_token` of Instagram, with `oauth_connection` and the id of the connection as their owner; `access_token` reads `access_token` at that address, and for a refresh of Google also the client id, the client secret and `refresh_token`; `disconnect` deletes every secret of the connection; a secret that cannot be read, written or deleted is `IntegrationsError::Secrets`. Tests in the documentation check that the module does not build without `secrets`.

## Consequences

- **The bridge to `zgm-credentials` can be written once it reads a secret by its UUID.**
- **The bridge has four calls to the module of credentials,** one for each function.
