# ADR-0011: `oauth_connections`: one connection of an owner through an integration, with the scopes the person consented to and the time of the access token; its tokens lie in the module of credentials, and an integration with connections is not deleted

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`migrations/20261128215613_create_oauth_connections.sql`, `tests/oauth_connections_table.rs`)

## Context

- **A connection is what stays after `finish`,** e.g. Anna, through the application's Google integration `7f3a…`, with access to her Drive, since 12:01. Later the module gives a valid access token through it, and disconnecting ends it.
- **Its tokens change often:** an access token of Google lives an hour, and a refresh gives a new one; Instagram's lives 60 days and is refreshed on its own.
- **`zgm-credentials` keeps machine secrets under an owner,** e.g. `(tenant, owner_type, owner_id, name)`, overwrites them by code and deletes all of one owner at once ([ADR-0001](0001-credentials-kept-by-another-module.md)).
- **A person may connect again,** e.g. after Google took away her access, or may want two accounts of one provider, e.g. a work and a private Google account.
- **A provider says, when it exchanges a code, which scopes the person consented to:** Google in its field `scope`, where Anna may have unticked some; Instagram in `permissions`, "a list of the permissions granted by the app user" (its documentation of Business Login, read on 2026-11-28, does not say whether a person can untick some). A person who cancels comes back with `error=access_denied` and no code, and gets no connection.
- **The database cannot reach the module of credentials.**

## Options considered

**Where the tokens lie:**

| Option | Pros | Cons |
|---|---|---|
| **A. In the module of credentials, as machine secrets whose owner is the connection's row,** e.g. `app | oauth_connection | 9b1c… | access_token` | the row keeps nothing of the tokens; a refresh overwrites them at the same address; disconnecting is one call | the module of credentials takes an owner from outside |
| **B. The UUIDs of the tokens in the row, as an integration keeps those of its secrets** | the same as an integration | what a refresh does is to be decided: overwrite the secret of a UUID, or make a new one and change the row; the module of credentials does neither for machine secrets today |

**How many connections an owner has through one integration:**

| Option | Pros | Cons |
|---|---|---|
| **A. One, `UNIQUE (tenant_id, oauth_client_id, owner_id)`: connecting again replaces its tokens and scopes** | dead connections do not pile up; two accounts of one provider are two owners the application gives | none found |
| **B. Several: every connect a new row** | nothing replaced | a dead connection stays until it is disconnected; telling a second account from connecting again would need the provider's id of the account, which names a person and breaks the link boundary |

**When an integration with connections is deleted:**

| Option | Pros | Cons |
|---|---|---|
| **A. The database refuses it, `ON DELETE RESTRICT`: the application disconnects the connections first** | the tokens are deleted in the module of credentials with them | one step more for the application |
| **B. The connections go with it, `ON DELETE CASCADE`, as the notes do** | one statement | the rows go, but their tokens stay in the module of credentials without an owner, and a refresh token still works at the provider |

**Which scopes a connection keeps:**

| Option | Pros | Cons |
|---|---|---|
| **A. Those the person consented to, as the provider gave them back** | the application knows, e.g., that it got no calendar, and can ask again | none found |
| **B. Those asked for, from the note** | the same as the note | the application believes it has the calendar, until the provider refuses a call |

## Decision

**Tokens: A. How many: A. Deleting an integration: A. Scopes: A** (decided by the maintainer on 2026-11-28: "well then A"; "A"; "A"; asked "what if on Insta the app asks for access to the posts and Anna does not agree", shown the documentation, "ok, then A"; on the whole table "ok").

```sql
CREATE TABLE zgm_integrations.oauth_connections (
    id                       uuid        PRIMARY KEY DEFAULT uuidv7(),
    tenant_id                uuid        NOT NULL,
    oauth_client_id          uuid        NOT NULL,   -- the integration, e.g. 7f3a…
    owner_id                 uuid        NOT NULL,   -- e.g. Anna
    scopes                   text[]      NOT NULL,   -- those she consented to
    access_token_expires_at  timestamptz NOT NULL,   -- e.g. 13:01 for Google
    created_at               timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at               timestamptz NOT NULL DEFAULT statement_timestamp(),

    CONSTRAINT oauth_connections_owner_unique UNIQUE (tenant_id, oauth_client_id, owner_id),
    CONSTRAINT oauth_connections_client_fkey FOREIGN KEY (tenant_id, oauth_client_id)
        REFERENCES zgm_integrations.oauth_clients (tenant_id, id) ON DELETE RESTRICT
);
```

- **The key is a UUID v7,** as the application keeps it and names the connection by it later.
- **No column of the tokens:** they are machine secrets with the id of the row as their owner.
- **`access_token_expires_at` says when the access token stops working,** so the module knows when to refresh without asking the module of credentials.
- **The unique constraint's index starts with `(tenant_id, oauth_client_id)`,** so it also serves the foreign key; the table has no other index. One of the connections of an owner, e.g. to list Anna's, comes with the function that needs it.
- **No `status` column:** when a provider takes the access away, the connection stays as it is, and the function that refreshes gives an error until the person connects again ([ADR-0014](0014-access-token.md)).
- **The trigger `touch_oauth_connections` sets `updated_at` on every change.** A connection is deleted for real.

## Why

- **Tokens in the module of credentials, under the row:** the module rewrites them on every refresh, so they are machine secrets, and the module of credentials already addresses them this way and deletes all of one owner at once.
- **One connection:** connecting again is the common case, and a dead row helps nobody; the application, not the provider's id of an account, says which account is which.
- **`RESTRICT`:** a token left without an owner would still open Anna's Drive.
- **The scopes consented to:** the connection says what its token can do.
- **Checked by tests,** with SQL by hand: a new connection gets a UUID v7 and the moment of its statement as both dates, also late in a transaction; a change sets `updated_at` to the moment of the change; a second connection of Anna through the same integration is refused, and Jan's through it and Anna's through another one are kept; a connection of an integration that does not exist, or of one of another tenant, is refused; an integration with a connection is not deleted, with the code of `RESTRICT`, 23001, and one without is; a connection without a tenant, an integration, an owner, scopes or a time is refused; the indexes are the primary key and the unique constraint, in its order.

## Consequences

- **A connection's row and its tokens live in two modules;** `finish` writes them one after the other, not in one transaction, as between them the code is exchanged over the network (decided by the maintainer on 2026-11-28, for `finish`: "if it is several seconds, it is rather not the way to do it, so do not complicate it"). The connection is written first, then its tokens ([ADR-0013](0013-finish.md)).
- **Deleting an integration takes disconnecting its connections first,** with `disconnect` ([ADR-0016](0016-disconnect.md)).
- **Postgres reports a refused deletion of an integration as `restrict_violation`,** not `foreign_key_violation`.
