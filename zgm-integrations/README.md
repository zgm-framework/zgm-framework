# zgm-integrations

The connections of an application's people with outside services over OAuth, such as Google Drive or Instagram, on PostgreSQL, under the application's tenants. It gives the steps of OAuth ready to use: the link to the consent screen, the way back, a valid access token whenever the application needs one, and disconnecting.

The module keeps no credentials and sends no request itself: the client ids, the secrets and the tokens lie in a module of credentials, and the requests go through the application's HTTP client, both reached through narrow traits the application implements in a few lines.

Part of [zgm-framework](../README.md), a collection of modules used by [leads.run](https://leads.run).

> **Status:** version 0.1, before the first release, and not yet tried with a real Google or Instagram application. The API may still change. Every design choice is written down in [docs/adr](docs/adr/README.md).

- **Two providers,** Google and Instagram (the Instagram API with Instagram Login), with PKCE for Google, and Instagram's token of an hour exchanged at once for one of 60 days.
- **A way back bound to the person signed in:** `finish` takes the owner and the integration from the application, and a state sent by someone else finds no note.
- **A valid token on every call:** refreshed first when it has little left, by one call at a time, also across several servers of the application; the old one while it works when the provider does not answer.
- **Connections that do not die unused:** a loop refreshes, once a day, Instagram's tokens in their last 30 days and Google's connections unused for five months.
- **Disconnecting revokes the access at Google,** then deletes the tokens and the connection.
- **No link to a person:** the tables keep plain UUIDs the application gives, and nothing that says whose they are, not even the id of the account at the provider.
- **Everything of a company hangs from `integrations.tenant_id(id)`,** and of one integration from `.integration_id(id)`.
- **It creates its own tables,** in the schema `zgm_integrations`.

## Contents

- [Install](#install)
- [Quick start](#quick-start)
- [Guide](#guide)
  - [The application's side: secrets and HTTP](#the-applications-side-secrets-and-http)
  - [Integrations](#integrations)
  - [Connecting](#connecting)
  - [A valid token](#a-valid-token)
  - [Disconnecting](#disconnecting)
  - [The loops in the background](#the-loops-in-the-background)
  - [Errors](#errors)
- [How it works](#how-it-works)
- [How it was tested](#how-it-was-tested)
- [Running the example and the tests](#running-the-example-and-the-tests)
- [Not there yet](#not-there-yet)

## Install

Requirements: PostgreSQL 18, `tokio`, `sqlx` 0.9, Rust 1.94.

```toml
[dependencies]
zgm-integrations = { git = "https://github.com/zgm-framework/zgm-framework", tag = "zgm-integrations-v0.1.0" }

# To implement the two traits the module takes:
async-trait = "0.1"
```

## Quick start

Everything below is taken from the example in [`examples/tour`](examples/tour), which runs every feature of the crate from start to end, with Google and Instagram answering from memory.

**1. Create the tables and the module, once, when the application starts.**

```rust
use zgm_integrations::{Integrations, JobError, Provider};

zgm_integrations::migrate(&pool).await?;
let integrations = Integrations::builder()
    .pool(pool.clone())
    .secrets(app_secrets)   // the application's bridge to its module of credentials
    .http(app_http)         // the application's bridge to its HTTP client
    .run_jobs_in_background(|error: JobError| {
        if let Some(connection) = &error.connection {
            // e.g. ask connection.owner_id to connect connection.integration_id again
        }
        eprintln!("{}: {}", error.job, error.error);
    })
    .build();
let in_app = integrations.tenant_id(app_id);
```

**2. An integration: what Google gave the application, entered by a person in the module of credentials, given by the UUIDs of its three secrets.**

```rust
let google = in_app
    .add_client(Provider::Google)
    .client_id_secret_id(client_id)
    .client_secret_secret_id(client_secret)
    .redirect_uri_secret_id(redirect_uri)
    .call()
    .await?;
```

**3. At 12:00 Anna clicks "Connect Google": the application sends her browser to the link.**

```rust
let link: String = in_app
    .integration_id(google.id)
    .start()
    .owner_id(anna_id)
    .scopes(["https://www.googleapis.com/auth/drive.file"])
    .call()
    .await?;
```

**4. At 12:01 Google sends her back to the redirect URI with `?code=…&state=…`.**

```rust
let connection = in_app
    .integration_id(google.id)
    .finish()
    .owner_id(anna_id)   // who is signed in, by the application
    .state(state)
    .code(code)
    .call()
    .await?;
```

**5. At 13:30 she uploads a file to her Drive, through the application.**

```rust
let token = in_app
    .integration_id(google.id)
    .access_token()
    .owner_id(anna_id)
    .call()
    .await?;
// send it to Google Drive: Authorization: Bearer {token.as_str()}
```

**6. She clicks "Disconnect Google".**

```rust
in_app
    .integration_id(google.id)
    .disconnect()
    .owner_id(anna_id)
    .call()
    .await?;
```

## Guide

### The application's side: secrets and HTTP

The builder takes two traits, both required; without either the code does not compile.

**`Secrets`** reaches the application's module of credentials, e.g. `zgm-credentials`. The module gives only a tenant and the address of a secret, never what it is for.

| Function | What the module asks | In `zgm-credentials` |
|---|---|---|
| `read_secret(tenant_id, secret_id)` | the value of a secret a person entered, e.g. the client id of an integration | reading a secret by its UUID, which it is yet to learn |
| `write_secret(tenant_id, owner_type, owner_id, name, value)` | write or overwrite a token of a connection, e.g. `oauth_connection`, `9b1c…`, `access_token` | `write_machine_secret` |
| `read_secret_of_owner(tenant_id, owner_type, owner_id, name)` | the token written last there | `read_machine_secret` |
| `delete_secrets_of_owner(tenant_id, owner_type, owner_id)` | delete every token of a connection | `delete_machine_secrets_of_owner` |

**`Http`** sends the module's requests to the providers, e.g. through `zgm-http-client`:

| Function | For |
|---|---|
| `post_form(address, form)` | the exchange of a code, Google's refresh, Google's revocation, Instagram's exchange of a code |
| `get(address, query)` | Instagram's exchange for 60 days, and its refresh |

A bridge gives back every answer, whatever its status, as `HttpAnswer { status, body }`: the module reads refusals itself. It follows no redirect, as the requests carry the client secret, and sends a request again only when it surely did not reach the provider, as a code works once. `zgm-http-client` does both by itself, and the documentation of `Http` has its bridge, three lines for each function. The module waits 30 seconds at most for each answer, whatever the bridge does.

### Integrations

`integrations.tenant_id(id)` gives the module within one tenant. An integration (an OAuth client) is what a provider gave an application: a client id, a client secret, and the address it sends people back to. A client every company of the application shares lies under a tenant of the application itself.

| Function | What it does |
|---|---|
| `add_client(provider)` with `client_id_secret_id`, `client_secret_secret_id`, `redirect_uri_secret_id` | writes an integration with the UUIDs of its three secrets, without checking them, and gives it as an `OAuthClient` with its id |
| `integration_id(id)` | the module with one integration, from which `start`, `finish`, `access_token` and `disconnect` hang; it does not ask the database |

- **A tenant may have several integrations of one provider,** e.g. one Google client for Drive and another for Ads. The module never picks one by its provider.
- **Each integration has its own redirect URI,** e.g. `/back/google`, so that on the way back the application knows which one it is.
- **The providers are a closed list,** `Provider::Google` and `Provider::Instagram`, as the module must know the addresses and the quirks of each.

### Connecting

| Function | What it does |
|---|---|
| `start()` with `owner_id`, `scopes` | writes a note for ten minutes, with a new state and, for Google, a PKCE verifier, and gives the link to the consent screen |
| `finish()` with `owner_id`, `state`, `code` | takes the note, exchanges the code at the provider, writes the connection, then its tokens, and gives it as an `OAuthConnection` |

- **`owner_id` is a plain UUID only the application knows the meaning of,** e.g. Anna's. Two accounts of one provider of one person are two owners the application gives.
- **The scopes are the provider's own words,** given as they are; the connection keeps those the person consented to, which may be fewer.
- **Google's link asks for a refresh token** with `access_type=offline`, and `prompt=consent` shows the consent screen every time, so that one who connects again gets one too.
- **The note is taken only by its state, of this tenant, integration and owner, within ten minutes,** in one statement, so a state is taken once; any other is `NoSuchAuthorization`, and a state of Anna's that someone else sends leaves her note to her.
- **When Anna clicks "Cancel",** the provider sends her back without a code, e.g. `?error=access_denied&state=…`: the application does not call `finish`, and the loop deletes the note.
- **Connecting again keeps the id of the connection,** and replaces its scopes and tokens.
- **The connection is written before its tokens,** so a failure between them leaves a connection without tokens, never tokens without a connection; connecting again mends it.

### A valid token

`access_token()` with `owner_id` gives an `AccessToken`, whose `Debug` does not show it.

- **A token with more than five minutes left (Google) or 30 days (Instagram)** is read from the module of credentials, and nothing is sent.
- **One with less is refreshed first,** Google's with its refresh token and Instagram's with itself, in a transaction that locks the connection: the new token is written, then its time. A refresh does not change the scopes. A new refresh token, if Google gives one, replaces the old.
- **Two calls at once send one request:** while one refreshes, another gives the old token at once if it still works, and otherwise waits for it and gives the new one.
- **When the provider does not answer** (nothing, nothing in 30 seconds, `429` or a `5xx`), the old token is given while it works, and the next call tries again. A refusal, e.g. `invalid_grant` after Anna took the access back in her Google account, is an error, and the connection stays as it is until she connects again.

### Disconnecting

`disconnect()` with `owner_id`, in a transaction that locks the connection, waiting for a refresh to end:

1. **Google's refresh token is revoked** at `https://oauth2.googleapis.com/revoke`. A refusal, a token that works no more, goes on; no answer is an error, and nothing is deleted, as it is not known whether the access ended. Instagram offers no revocation: its token is only forgotten.
2. **The tokens are deleted,** then **the connection.**

An owner with no connection is `Ok(())`: there is nothing to end, e.g. after a second click in another tab. A connection without tokens is ended without a request.

### The loops in the background

`build()` starts two loops, required by the builder with `run_jobs_in_background`, which end with the last clone of `Integrations`:

| `Job` | When | What |
|---|---|---|
| `DeleteExpiredAuthorizations` | at once, then every two minutes | deletes the notes nobody came back for, in batches of 100 with a pause of 300 ms, in every tenant |
| `RefreshTokens` | at once, then every 24 hours | refreshes Instagram's tokens in their last 30 days, and Google's connections unused for five months until six, when Google ends an unused refresh token; in every tenant, each connection once a pass |

A job that fails goes to the application's function as a `JobError { job, error, connection }`, and its loop goes on; a panic in the function does not stop it either. `connection` names the connection whose token could not be refreshed, e.g. so that the application asks its owner to connect again. A connection past saving gets one attempt a day while it is in its window, and none after.

### Errors

| Error | When |
|---|---|
| `NoSuchIntegration` | `start` on an integration the tenant does not have |
| `NoScopes` | `start` without scopes |
| `NoRandomness` | the operating system gave no random bytes for the state or the verifier |
| `NoSuchAuthorization` | `finish` found no note with its state, of its tenant, integration and owner, within ten minutes |
| `NotConnected` | `access_token` found no connection of the owner through the integration |
| `NotRefreshed` | `access_token` waited for another call refreshing a token that had run out, and that call got none |
| `Http(HttpError)` | the bridge gave no answer of the provider |
| `TimedOut` | the provider gave no answer in 30 seconds |
| `ProviderRefused { status, error }` | the provider answered with another status than one of success; `error` is its short word, e.g. `invalid_grant` |
| `UnexpectedAnswer(field)` | an answer of success without what the module needs, e.g. Google's without a `refresh_token`; it names the field, never a value |
| `Secrets(SecretsError)` | the bridge to the module of credentials could not read, write or delete a secret |
| `UnknownProvider(word)` | the database holds a provider the module does not know; only SQL by hand writes one |
| `Database(sqlx::Error)` | the database failed |
| `Migration(MigrateError)` | `migrate` failed |

## How it works

**The tables,** in the schema `zgm_integrations`, each with a `tenant_id uuid` and no foreign key to the tenants, which live in another module:

- **`oauth_clients`:** an integration, with `id` (a UUID v7), `provider`, and the UUIDs of its three secrets.
- **`oauth_authorizations`:** a note from `start` to `finish`, with the integration, the owner, the state (unique), the PKCE verifier, the scopes asked for and `expires_at`; it goes with its integration (`ON DELETE CASCADE`).
- **`oauth_connections`:** a connection, with `id` (a UUID v7), the integration, the owner, the scopes consented to and `access_token_expires_at`; one for an owner through an integration (`UNIQUE (tenant_id, oauth_client_id, owner_id)`). An integration with connections is not deleted (`ON DELETE RESTRICT`), as their tokens lie elsewhere.

A note and a connection point to their integration with `(tenant_id, oauth_client_id)`, so the database refuses a link across tenants. The tokens of a connection are machine secrets in the module of credentials, whose owner is `oauth_connection` and the id of its row. Every time, e.g. of a note or of a token, is written and compared by the clock of the database.

**Locks.** A refresh, a pass of the loop and a disconnection lock the row of the connection with `FOR UPDATE`; a call that finds it locked does not wait while the old token still works, and a pass of the loop leaves it (`SKIP LOCKED`). The loop that deletes notes takes them with `FOR UPDATE SKIP LOCKED` too, so several copies of the application work side by side.

**Migrations.** `migrate` creates the schema, the tables, and the module's own history of migrations, `zgm_integrations._sqlx_migrations`, apart from the application's. It is safe to call again and from several copies at once.

## How it was tested

There are 101 tests: 82 in [`tests/`](tests), through the public API, on PostgreSQL 18, each on a new, empty database, with secrets kept in memory and providers answering from memory that remember every request and can hold an answer back, and 19 unit tests, among them the reading of the providers' answers, the PKCE challenge against the vector of RFC 7636, the descriptions of the providers and the limit of 30 seconds. The tables are checked with SQL by hand: their keys, foreign keys and indexes. Two calls at once, a call and the loop, and a disconnection during a refresh are tested with a real lock of the database, the waiting seen in `pg_stat_activity`. The loops are tested with the clock of `tokio` paused. Tests in the documentation check that the module does not build without each of its three required builder steps.

Unlike `zgm-settings`, the module was not broken on purpose part by part, and nothing was measured. Its answers of the providers come from their documentation, read between 2026-11-28 and 2026-12-03; no real answer of Google or Instagram has been seen yet.

## Running the example and the tests

The example and the tests need a PostgreSQL 18 database in `DATABASE_URL`. Commands are in the [`justfile`](justfile).

```bash
docker run -d --name integrations-postgres -e POSTGRES_PASSWORD=postgres -p 5432:5432 postgres:18
export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres

just          # runs the tour: cargo run --example tour
just test     # the tests, each on a new, empty database
just build    # only compiles
```

The tour prints what it does, and every request the pretend providers get, with the names of its fields and never a secret: an integration with Google, Anna's link and her way back, a token without a request, the same token refreshed a few seconds later (the pretend Google gives a first token of five minutes and two seconds), Instagram's exchange for 60 days, the errors of someone who never connected and of a way back used twice, and disconnecting Google, with its revocation, and Instagram, without one. Each run uses a new tenant, and leaves its two integrations in the database.

## Not there yet

- **A real Google and a real Instagram:** a small server with a "Connect Google" button, against an application registered at Google, comes with the first check on real providers. Until then, what Instagram really answers, whether it takes the form encoded as `application/x-www-form-urlencoded`, and the shape of its refusals of a refresh are as its documentation shows them, or guessed.
- **The bridge to `zgm-credentials`,** which cannot read a secret by its UUID yet.
- **Deleting an integration,** and listing the connections of an owner or of an integration.
- **More providers.**
- **A separate database account for migrations,** and **a check at startup** that the migrations are applied.

## Decisions

Every choice in this crate has a record in [docs/adr](docs/adr/README.md): the context, the options considered with their costs, the decision and why. The records describe the decisions in force today.

## Security

Please report vulnerabilities privately; see [SECURITY.md](../SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
