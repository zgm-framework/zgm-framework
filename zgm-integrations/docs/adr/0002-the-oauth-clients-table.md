# ADR-0002: `oauth_clients`: one row per client, `id` (UUID v7), `tenant_id`, `provider`, the UUIDs of its three secrets and two dates; a client every company shares lies under a tenant of the application; several clients of one provider in a tenant are allowed

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`migrations/20261128105302_create_oauth_clients.sql`, `tests/oauth_clients_table.rs`)

## Context

- **Before anybody can connect, an application is registered with the provider,** e.g. in the Google Cloud console or in Meta for Developers, which gives a client id and a secret. For Instagram, reaching the accounts of other people also takes App Review and Business Verification.
- **Usually the author of the application registers it once for every company:** Anna of the company Kowalski clicks "Connect Instagram" and sees "leads.run wants access to your account". A company with an application of its own, e.g. to have its own name on the consent screen, is rarer.
- **Everything in the repository lies under a tenant,** so that the modules stay flexible.
- **The client id, the secret and the redirect URI of a client are three secrets in a module of credentials,** which a person enters there; the client keeps their UUIDs ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **In `zgm-iam` a function of one user hangs from that user,** e.g. `in_kowalski.user_id(anna.id).set_state(…)`.

## Options considered

**Whose a client is:**

| Option | Pros | Cons |
|---|---|---|
| **A. A row under a tenant; a client every company shares lies under a tenant of the application** | everything lies under a tenant, as in every module; a company can have an application of its own later without a change | the application creates a tenant of its own and gives it to the module |
| **B. A row without a tenant, one per provider for the whole application** | no tenant of the application | a table outside the tenants; a company's own application would need another table |
| **C. A copy of the shared client in every company** | each company finds its client under itself | the same values in every tenant, to keep the same |

**Which client a connection uses:**

| Option | Pros | Cons |
|---|---|---|
| **A. The application names it by its id,** e.g. `in_app.integration_id(google.id).start()`; a client that does not exist is an error | the module never guesses; the same as a function of one user in `zgm-iam` | the application keeps which client is which |
| **B. The module looks it up, e.g. in the tenant of the company and then in the tenant of the application** | the application names only the provider | the module knows which tenant is the application's; a rule that can pick the wrong client |

**Clients of one provider in a tenant:**

| Option | Pros | Cons |
|---|---|---|
| **A. Several,** e.g. one Google client for Drive and another for Ads, each verified by Google on its own | room for an application that needs two; no conflict, as a client is always named by its id | which is which, only the application knows |
| **B. At most one: `UNIQUE (tenant_id, provider)`** | the client of a tenant and a provider is found by the provider | a second client means a migration; adding the constraint later fails once a tenant has two |

## Decision

**Whose: A. Which: A. Several: A** (decided by the maintainer on 2026-11-28: on the shared client "yes, then yes"; on a table without a tenant "but everything always has to be under a tenant, a tenant app will be created later and everything will be under it, and it comes to the same, but tenants are there so that the modules are flexible"; on which client "if there is no client, that is an error, and anyway connect should only be on a concrete integration, the same as blocking a user or changing the state is on a concrete user in iam"; on the shape "yes, I think that is ok"; on several "then let there be two, since it is no problem and it will probably come in handy"; on the three columns "ok").

```sql
CREATE TABLE zgm_integrations.oauth_clients (
    id                       uuid        PRIMARY KEY DEFAULT uuidv7(),
    tenant_id                uuid        NOT NULL,   -- e.g. the tenant of the application
    provider                 text        NOT NULL,   -- e.g. 'google' or 'instagram'
    client_id_secret_id      uuid        NOT NULL,   -- the UUIDs of three secrets in the
    client_secret_secret_id  uuid        NOT NULL,   -- module of credentials
    redirect_uri_secret_id   uuid        NOT NULL,
    created_at               timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at               timestamptz NOT NULL DEFAULT statement_timestamp(),

    CONSTRAINT oauth_clients_tenant_id_id_unique UNIQUE (tenant_id, id)
);
```

- **The id is a UUID v7 from the database,** the only key of the row.
- **`tenant_id` is a plain UUID, with no foreign key,** as in `zgm-settings`: the tenants live in another module.
- **`provider` is `text`;** the module's code names the providers ([ADR-0005](0005-the-providers-are-a-closed-list.md)) and the database does not check the word.
- **The three secrets are plain UUIDs, required, with no foreign key,** as they live in another module; nothing checks that they exist ([ADR-0004](0004-add-client.md)). The suffix `_secret_id` says that a column holds the UUID of a secret, not the client id itself.
- **No unique constraint on the provider.** A client is found by its id through the primary key.
- **`UNIQUE (tenant_id, id)`, unique because the id alone is,** so that a row of another table can point to a client together with its tenant, and the database refuses a link across tenants, as the notes of authorizations do ([ADR-0007](0007-the-oauth-authorizations-table.md)); `zgm-credentials` does the same for its scopes. Its index starts with the tenant, so it also finds the clients of one tenant, and the table needs no index of its own on `tenant_id`.
- **The trigger `touch_oauth_clients` sets `updated_at` on every change.** The row is deleted for real; there is no soft deletion.
- **A connection lies under the tenant of its client,** e.g. Anna's connection under the tenant of the application (`app | Anna | google`): links do not leave a tenant, and that Anna works for the company Kowalski only the application knows.

## Why

- **Under a tenant:** a module with a tenant at its root serves both an application with one shared client and one in which a company has its own, with the same table and the same calls.
- **Named by its id:** the module has no rule to get wrong about which client a connection uses; the application, which registered the clients, knows.
- **Several of one provider:** the module never picks a client by its provider, so two do not confuse it, and Google verifies each client, with its scopes, on its own.
- **A UUID v7:** one that starts with the time keeps new rows at the end of the index.
- **UUIDs of secrets, no values:** the client id, the secret and the redirect URI lie in the module of credentials ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **Checked by tests,** with SQL by hand: a new row gets a UUID v7 and the moment of its statement as both dates, also late in a transaction; a change sets `updated_at` to the moment of the change, whatever the statement says; two clients of one provider in one tenant are two rows with two ids; the same provider in two tenants is two rows; a row without a tenant, a provider or any of its three secrets is refused; the indexes are the primary key and `(tenant_id, id)`, in this order.

## Consequences

- **The application creates a tenant of its own,** e.g. in `zgm-iam`, for the clients every company shares, and keeps its UUID.
- **The application keeps which client is which,** e.g. that `7f3a…` is the Google client for Drive.
- **A tenant deleted in another module leaves its clients here,** and a secret deleted in the module of credentials leaves its UUID here. What happens to them is decided later.
- **Any text is a provider to the database.** Only the providers the module knows are written by its functions.
