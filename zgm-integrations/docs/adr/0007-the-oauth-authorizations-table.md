# ADR-0007: `oauth_authorizations`: a note from `start` to `finish`, with the integration, the owner, the state and the PKCE verifier in the clear, the scopes and a time of ten minutes; the loop of background jobs deletes the notes nobody came back for

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`migrations/20261128153504_create_oauth_authorizations.sql`, `tests/oauth_authorizations_table.rs`)

## Context

- **Between `start` and `finish` the person is at the provider,** e.g. Anna clicks "Connect Google" at 12:00 and Google sends her browser back to the redirect URI at 12:01, to a page of the application's front end or an endpoint of its back end. No webhook is involved: the application gets `code` and `state` in the address and calls `finish`.
- **From `code` and `state` alone the module would not know** who connects, through which integration, with which scopes, nor the PKCE verifier to send with the code. So `start` keeps a note, and `finish` finds it by the state.
- **A tenant may have two integrations of one provider** ([ADR-0002](0002-the-oauth-clients-table.md)), and `finish` needs the secrets of the one used.
- **The person may never come back,** e.g. she closes the tab of Google.
- **`zgm-iam` and `zgm-credentials` run their periodic jobs in a loop** started by their builders with `run_jobs_in_background`.
- **RFC 6749 recommends that a code live at most ten minutes;** nothing sets how long a note may wait for a person.

## Options considered

**How a note names what the person connects through:**

| Option | Pros | Cons |
|---|---|---|
| **A. The integration, `oauth_client_id`** | `finish` knows whose secrets exchange the code; the integration knows its provider | none |
| **B. The provider, as in the first outline** | readable | with two integrations of Google, it does not say which |

**Where the state and the PKCE verifier lie:**

| Option | Pros | Cons |
|---|---|---|
| **A. In the note, in the clear** | one write in one table | a copy of the database holds them while they live |
| **B. The verifier in the module of credentials** | no secret in this module | two writes in another module for a value that lives minutes |

**Who deletes the notes nobody came back for:**

| Option | Pros | Cons |
|---|---|---|
| **A. Every `start` deletes the expired notes of its tenant** | nothing runs in the background | nothing is deleted while nobody connects; a second way next to a loop the module needs anyway |
| **B. The loop of background jobs, as in `zgm-iam` and `zgm-credentials`** | one place for the module's periodic work, e.g. later the refresh of Instagram's tokens | the application starts it, with the builder |

**How long a note lives:**

| Option | Pros | Cons |
|---|---|---|
| **A. Ten minutes, a constant of the module** | enough to sign in to Google and consent; nothing to set | a change is a new version of the module |
| **B. A setting of the tenant** | changed without a new version | a trait of settings in the builder for a value nobody needs to change yet |

## Decision

**Names: A. Lie: A. Deletes: B. Lives: A** (decided by the maintainer on 2026-11-28: on the integration "well, the integration, save it as you propose"; on the clear text "well, I don't know… maybe in the clear?"; on deleting "well, A, I guess, but a loop for cleaning can be made, because soon something else will possibly need deleting, and other modules already have something like that", then "ok" to the loop alone; on the time "well, all right, 10 min can be, I guess"; on the whole table "ok").

```sql
CREATE TABLE zgm_integrations.oauth_authorizations (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tenant_id        uuid        NOT NULL,
    oauth_client_id  uuid        NOT NULL,   -- the integration, e.g. 7f3a…
    owner_id         uuid        NOT NULL,   -- whose the connection will be, e.g. Anna
    state            text        NOT NULL,
    pkce_verifier    text,                   -- NULL for Instagram
    scopes           text[]      NOT NULL,
    expires_at       timestamptz NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at       timestamptz NOT NULL DEFAULT statement_timestamp(),

    CONSTRAINT oauth_authorizations_state_unique UNIQUE (state),
    CONSTRAINT oauth_authorizations_client_fkey FOREIGN KEY (tenant_id, oauth_client_id)
        REFERENCES zgm_integrations.oauth_clients (tenant_id, id) ON DELETE CASCADE
);

CREATE INDEX oauth_authorizations_client_idx
    ON zgm_integrations.oauth_authorizations (tenant_id, oauth_client_id);
CREATE INDEX oauth_authorizations_expires_at_idx
    ON zgm_integrations.oauth_authorizations (expires_at);
```

- **The key is a number,** as a note never leaves the module and `finish` finds it by its state.
- **The integration is pointed to with its tenant,** so the database refuses a note under another tenant than its integration; deleting an integration deletes its notes, which are of no use without it. The foreign key has its index.
- **`owner_id` is a plain UUID the application gives,** e.g. Anna's id; who she is, only the application knows.
- **The state is unique,** and its index is how `finish` finds a note.
- **`expires_at` is ten minutes after `start`,** written by `start`; `finish` refuses a later note, and the loop finds the old ones through their index ([ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md)).
- **The trigger `touch_oauth_authorizations` sets `updated_at` on every change.** A note is deleted for real.

## Why

- **The integration, not the provider:** it says whose secrets exchange the code, also when a tenant has two of one provider.
- **In the clear:** to take Anna's connection one would need at once a copy of the database from those minutes, her code, which went only through her browser, and the secret of the integration from the module of credentials.
- **The loop:** the module needs one anyway for its later periodic work, and the other modules have the same.
- **Ten minutes:** as long as RFC 6749 lets a code live, and enough to sign in and consent; a setting can come when somebody needs another time.
- **Checked by tests,** with SQL by hand: a new note gets a number and the moment of its statement as both dates, also late in a transaction; a change sets `updated_at` to the moment of the change; two notes with one state are refused; a note of an integration that does not exist, or of one of another tenant, is refused; deleting an integration deletes its notes and only them; a note without a PKCE verifier is kept; a note without a tenant, an integration, an owner, a state, scopes or a time is refused; the indexes are of `expires_at`, of `(tenant_id, oauth_client_id)` and of `state`.

## Consequences

- **The builder of the module requires `run_jobs_in_background`,** as those of `zgm-iam` and `zgm-credentials` do ([ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md)).
- **An expired note stays until the loop deletes it,** at most about two minutes, and `finish` refuses it meanwhile.
- **A copy of the database holds the states and the verifiers of the notes it caught,** each for at most ten minutes of use.
