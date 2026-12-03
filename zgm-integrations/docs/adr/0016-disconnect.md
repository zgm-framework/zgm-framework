# ADR-0016: `disconnect`, on one integration with an owner, revokes the access at Google, then deletes the tokens and the connection; with no answer of Google it deletes nothing, and an owner with no connection is not an error

> **Status:** accepted
> **Date:** 2026-12-03
> **Applies to:** `zgm-integrations` (`IntegrationScope::disconnect`, `Secrets::delete_secrets_of_owner`, `exchange::revoke`, `Description::revoke_url`, `repository::{lock_connection_of_owner, delete_connection}`, `tests/disconnect.rs`)

## Context

- **Anna clicks "Disconnect Google" in the application.** Her connection is a row of the module ([ADR-0011](0011-the-oauth-connections-table.md)), and its tokens lie in the module of credentials, with the row as their owner ([ADR-0009](0009-the-trait-of-secrets.md)).
- **Google revokes a token:** a `POST` of `https://oauth2.googleapis.com/revoke`, `application/x-www-form-urlencoded`, with `token`, "an access token or a refresh token"; "If the token is an access token and it has a corresponding refresh token, the refresh token will also be revoked"; `200` on success and `400` with an error code otherwise; "it might take some time before the revocation has full effect" (Google's documentation, read on 2026-12-03 through a summary of the page, not word for word). RFC 7009 describes the same request.
- **Instagram's documentation offers no way for an application to revoke a token,** nor a call when a person removes the application (the pages of the business login, its overview and the reference, read on 2026-12-03).
- **A refresh holds the connection locked while it writes a new token** ([ADR-0014](0014-access-token.md), [ADR-0015](0015-the-loop-that-refreshes-tokens.md)).
- **A connection may be without tokens,** after a failure in `finish` ([ADR-0013](0013-finish.md)).

## Options considered

**Whether the access is revoked at the provider:**

| Option | What Anna sees in the settings of her Google account |
|---|---|
| **A. Only the tokens and the row are deleted** | the application stays among those with access, and its refresh token works at Google until six months unused end it |
| **B. The access is revoked at Google first, then everything deleted; Instagram's only deleted** | the application is gone from the list, and the access really ends |

**When Google does not answer** (no answer, none in 30 seconds, `429` or a `5xx`), and it is not known whether the access was revoked:

| Option | What Anna sees |
|---|---|
| **A. The tokens and the row are deleted all the same** | "Disconnected", while the refresh token works at Google, held by nobody, and the application stays on her list |
| **B. An error, and nothing deleted** | "Could not disconnect, try again in a moment"; the connection works until she does |

**An owner with no connection,** e.g. Anna clicked "Disconnect" in two tabs:

| Option | What the application does with the second click |
|---|---|
| **A. `IntegrationsError::NotConnected`, as `access_token`** | tells it apart, and shows Anna no error |
| **B. Success: there is nothing to end** | nothing: Anna sees "Disconnected" |

## Decision

**B, B, B** (decided by the maintainer on 2026-12-03: "B"; "ok then B"; "ok B"; on the whole shape, with the details chosen by Claude below, "ok"). The call has the shape of `access_token` ([ADR-0014](0014-access-token.md)).

```rust
in_app
    .integration_id(google.id)
    .disconnect()
    .owner_id(anna_id)
    .call()
    .await?;   // Ok(()) also when there was no connection
```

In a transaction that locks the connection, waiting for a refresh of its token to end:

1. **No connection:** `Ok(())`, with nothing read, sent or deleted.
2. **Google:** its refresh token is read and sent to the address of revocation. `200`, or a refusal (`400`, a token that works no more, e.g. Anna took the access back herself), and the disconnection goes on; no answer is the error, and nothing is deleted.
3. **The tokens are deleted** through `Secrets`, then **the connection**, and the lock goes with the transaction.

Details chosen by Claude, in the shape the maintainer accepted:

- **The refresh token is revoked, not the access token:** the access token may have run out, and then Google might not revoke the refresh token with it.
- **`Secrets` gets a fourth function,** `delete_secrets_of_owner(tenant, "oauth_connection", 9b1c…)`, every secret of the owner at once; in `zgm-credentials`, `delete_machine_secrets_of_owner`. An owner with no secret is not an error.
- **A connection whose refresh token cannot be read sends nothing to Google,** and goes on, e.g. one left without its tokens by `finish`. When the module of credentials is not reached at all, deleting the tokens fails anyway.
- **Tokens that cannot be deleted** are `IntegrationsError::Secrets`, and the connection stays, its access already revoked: the next click gets a refusal of Google, and ends it.
- **The address of revocation is in the description of the provider** ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)): Google's, and none for Instagram.
- **Any answer of success revokes,** its body not read; a refusal is any other status but `429`, as for a refresh.

## Why

- **Revoking at Google:** for Anna, "Disconnect" means the application loses the access, not only that it forgets the key.
- **Nothing deleted without an answer:** deleting all the same would break that quietly, and an outage of Google is short; Anna clicks again.
- **Success with no connection:** Anna wanted no connection, and there is none; an error would make every application add the same exception.
- **Tokens before the row, in the lock:** never tokens without a connection, as in `finish`, and a refresh that ends while the connection is being ended cannot write a token after its deletion.
- **Checked by tests,** on a database, with secrets in memory and providers answering from memory: Google's disconnection sends one `POST` to the address of revocation with exactly `token` and the refresh token, deletes the secrets of the connection and its row, and `access_token` is `NotConnected` after it; Instagram's sends nothing and reads no token; a refusal of Google with `invalid_token` ends the connection; with no answer, and with a `503`, the error, nothing deleted, and the old token still given; Bob, another integration and another tenant are `Ok` with nothing read, sent or deleted, and a second click of Anna sends nothing more; a connection without tokens is ended without a request; tokens that cannot be deleted leave the connection with its tokens, and the next click, refused by Google, ends it; a disconnection while a refresh waits for Google waits for the lock, and after both no token and no row is left, also the new access token. Unit tests: a revocation is done on any answer of success, refused on a `400`, without an answer on a `503`, and timed out when no answer comes, by the clock of the test paused.

## Consequences

- **The bridge of the application implements `delete_secrets_of_owner`.**
- **Instagram's token still works at Instagram until its 60 days run out,** held by nobody; the person removes the application in Instagram's settings to end it at once.
- **Disconnecting Google may wait up to 30 seconds** for its answer, and for a refresh that holds the connection.
- **While Google is down, nobody can disconnect Google;** the person can take the access back in the settings of the Google account, and a later click then ends the connection.
