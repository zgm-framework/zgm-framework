# ADR-0004: `Integrations` is built on a pool, a tenant is chosen with `tenant_id`, and `add_client` writes a client with the UUIDs of its three secrets, without checking them

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/integrations.rs`, `src/tenant_scope.rs`, `src/oauth_client.rs`, `src/repository.rs`, `tests/add_client.rs`; the loop the builder starts: [ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md))

## Context

- **A client every company shares is added once,** e.g. when the author registers the application with Google, and a company with an application of its own adds one later, at any time.
- **The values of a client are three secrets a person entered in a module of credentials;** the client is given their UUIDs ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **In `zgm-settings` and `zgm-iam` the module is built with `builder()`,** and the functions of one tenant hang from `tenant_id(id)`, so none can be called without the tenant.

## Options considered

**Where a client is given:**

| Option | Pros | Cons |
|---|---|---|
| **A. A function, `add_client`, called when the application wants** | a client can be added at any time, e.g. by a company that registers its own application | the application calls it once, e.g. at deployment |
| **B. The builder, when the application starts** | nothing to call | the clients known when the program starts are all there are |

**Whether `add_client` checks the secrets:**

| Option | Pros | Cons |
|---|---|---|
| **A. It does not: a secret that cannot be read is an error of the module of credentials when the client is used,** which this module passes on | one write in one table; the trait is not needed to add a client | a wrong UUID is seen only when somebody connects |
| **B. It reads them through the trait first** | a wrong UUID is seen at once | a secret deleted later fails anyway when the client is used, so the check does not spare that error |

**What the builder takes:**

| Option | Pros | Cons |
|---|---|---|
| **A. Only the pool for now (and, since [ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md), the loop); the trait of credentials comes with the first function that reads a secret** | no trait before it has a function | the builder gains a field later |
| **B. The pool and the trait now** | the builder is complete at once | a trait with no function decided yet |

## Decision

**Where: A. Check: A. Builder: A** (decided by the maintainer on 2026-11-28: on the builder "it does not give it in the builder at the start; I mean it may, but it does not have to, there should be methods ready to add a new integration, simply"; on the check "it does not check; if it cannot read, credentials will throw an error, probably, and this one will pass it up, and that is it"; on the whole shape, with the builder and the names, "ok").

```rust
let integrations = Integrations::builder()
    .pool(pool)
    .secrets(app_secrets)   // since ADR-0009
    .http(app_http)         // since ADR-0012
    .run_jobs_in_background(|error: JobError| eprintln!("{}: {}", error.job, error.error))
    .build();
let in_app = integrations.tenant_id(app_id);

let google = in_app
    .add_client(Provider::Google)
    .client_id_secret_id(client_id)          // the UUIDs of three secrets
    .client_secret_secret_id(client_secret)  // in the module of credentials
    .redirect_uri_secret_id(redirect_uri)
    .call()
    .await?;                                 // an OAuthClient, with its id, e.g. 7f3a…
```

- **`Integrations` keeps the pool and the handle of its loop** ([ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md)); `tenant_id` gives the module within a tenant without asking the database.
- **`add_client` takes the provider first and the three UUIDs by name,** so that a client id cannot be given in the place of a secret. It is one `INSERT … RETURNING id`, and it gives an `OAuthClient` with what was written.
- **Each call adds a client of its own,** also a second one of the same provider in the same tenant ([ADR-0002](0002-the-oauth-clients-table.md)).
- **A failing database is `IntegrationsError::Database`,** and nothing is written then.

## Why

- **A function:** a client is not known only when the program starts, e.g. a company's own application comes later.
- **No check:** the error of a secret that cannot be read has to be handled when the client is used in any case, so checking when it is added would be a second place for the same error.
- **No trait before it had a function:** the trait was decided with the function that first reads a secret, `start` ([ADR-0009](0009-the-trait-of-secrets.md)); `add_client` does not use it.
- **Checked by tests,** with a real database and no module of credentials: `add_client` writes one row of the tenant, with the provider as `google` and the three UUIDs, and gives the client with its UUID v7; Instagram is written as `instagram`; a second client of the same provider is a new one; a client lies under the tenant it was added in; without the tables it is an error of the database.

## Consequences

- **A UUID of a secret that does not exist is written as given,** and seen only when the client is used.
- **The builder requires the trait of secrets,** since `start` reads them ([ADR-0009](0009-the-trait-of-secrets.md)), so a test of `add_client` builds the module with secrets too, kept in memory.
- **There is no function yet to read, change or delete a client;** they come when something needs them.
