# ADR-0014: `access_token`, on one integration with an owner, gives a valid access token, refreshed first when it has less than five minutes (Google) or 30 days (Instagram) left, by one call at a time

> **Status:** accepted
> **Date:** 2026-12-03
> **Applies to:** `zgm-integrations` (`IntegrationScope::access_token`, `src/access_token.rs`, `AccessToken`, `src/exchange.rs`, `src/provider.rs`, `Secrets::read_secret_of_owner`, `repository::{select_connection, lock_connection, set_access_token_lifetime}`, `IntegrationsError::{NotConnected, NotRefreshed}`, `tests/access_token.rs`)

## Context

- **At 13:30 Anna uploads a file to her Google Drive in the application,** which asks the module for her access token and sends the file to Google Drive itself: the module calls no API of a provider.
- **A connection keeps when its access token runs out** ([ADR-0011](0011-the-oauth-connections-table.md)), and its tokens lie in the module of credentials ([ADR-0009](0009-the-trait-of-secrets.md)).
- **Google's access token lives an hour,** and its refresh token gives a new one: a `POST` of a form to `https://oauth2.googleapis.com/token` with `grant_type=refresh_token`, the refresh token, the client id and the client secret (RFC 6749, section 6; Google's documentation, read on 2026-12-03).
- **Instagram's token lives 60 days and is refreshed with itself:** a `GET` of `https://graph.instagram.com/refresh_access_token` with `grant_type=ig_refresh_token` and the token, only when it is "at least 24 hours old but has not expired"; the new one lives 60 days from the refresh, and "Tokens that have not been refreshed in 60 days will expire and can no longer be refreshed" (Meta's documentation, read on 2026-12-02).
- **The application may run on several servers,** and two of its requests may ask for one token at the same moment.

## Options considered

**One mechanism or one for each provider:** the maintainer asked whether Instagram's token could not be refreshed every hour too, with one mechanism for both. Every hour it cannot, as Instagram refreshes only a token a day old; one mechanism it can: "when the token has less than X left, refresh it first", with an X and a request for each provider.

**How the application names the connection:**

| Option | What the application keeps |
|---|---|
| **A. `in_app.integration_id(google.id).access_token().owner_id(anna_id)`, as `start` and `finish`** | nothing new |
| **B. `in_app.connection_id(9b1c…).access_token()`** | `9b1c…` from `finish`, beside Anna in a table of its own |

**X for Instagram** (five minutes for Google, so that the application always gets a token that works five more):

| Option | Refreshes | E.g. a call on 10 and 20 January, the token until 31 January |
|---|---|---|
| **A. 30 days** | at most once a month | 10 January: 21 days left, refreshed until 11 March; 20 January: 50 left, not refreshed |
| **B. 59 days** | at most once a day | both refreshed, until 21 March |

**When refreshing happens:**

| Option | E.g. 1,000 connections with Google, 50 used in a day |
|---|---|
| **A. When the application asks for a token, and for Instagram also a loop of background jobs** | at most 1,200 refreshes a day, only of those used; after the application's server was down, the first call refreshes |
| **B. Only a loop of background jobs** | 24,000 refreshes and writes a day, also of those nobody uses; after the server was down, dead tokens until the loop catches up |

**Two calls at once that both need a refresh:**

| Option | Pros | Cons |
|---|---|---|
| **A. Both ask the provider, the later write wins** | nothing to build | two requests; whether Instagram's second refresh ends the first token, its documentation does not say |
| **B. The first locks the connection in the database while it refreshes, the second waits and takes the new token** | one request; works across servers | a connection of the pool held while waiting |

**A refusal of the provider,** e.g. `invalid_grant` after Anna took the access back in the settings of her Google account:

| Option | Pros | Cons |
|---|---|---|
| **A. An error, and the connection stays as it is** | nothing to build | every later call asks the provider again, and is refused again |
| **B. An error, and the connection marked as broken in a new column** | later calls refused at once | a column and its rules |
| **C. An error, and the connection deleted with its tokens** | nothing left behind | an answer read wrongly deletes a connection that works |

**A provider that does not answer,** e.g. Instagram down on 10 January, while the old token works 21 more days:

| Option | Pros | Cons |
|---|---|---|
| **A. The old token, while it works; the next call tries again** | the application works through an outage of the provider | the outage is not seen by the application |
| **B. An error** | the outage is seen | the application stops, with a token that works |

## Decision

**One mechanism; A; A (30 days); A; B; A; A** (decided by the maintainer: on 2026-12-02, "ok" to one mechanism, and "well then A" to how the connection is named; on 2026-12-03, "well then every 30 days", after asking what using Instagram had to do with Anna signing in, which it has not, it is the application asking for her token, whether reading data from Instagram was any different, which it is not, and whether it could not be every hour as for Google, which Instagram refuses; "ok" to refreshing on a call, after asking "shouldn't the user's action not trigger the refreshing, only the loop of the module underneath?"; "well then B"; "well then A"; "A"; on the whole shape, with the details chosen by Claude below, "ok").

```rust
let token: AccessToken = in_app
    .integration_id(google.id)
    .access_token()
    .owner_id(anna_id)
    .call()
    .await?;
// token.as_str() == "ya29…"
```

In order:

1. **The connection is read, without a lock;** none is `IntegrationsError::NotConnected`, with nothing read or sent.
2. **A token with at least X left, five minutes for Google and 30 days for Instagram, is read through `Secrets` and given;** nothing is sent. This is the usual way.
3. **A token with less is refreshed in a transaction that locks the connection:** the request goes through `Http`, the new token is written through `Secrets`, then the new time of the token in the database, and the lock goes with the transaction.

Details chosen by Claude, in the shape the maintainer accepted:

- **A refusal is any status but one of success, `429` or a `5xx`,** e.g. `400` with `invalid_grant`: `IntegrationsError::ProviderRefused`, also while the old token works. **No answer is none at all, none in 30 seconds, `429` or a `5xx`:** the old token while it works, otherwise the error.
- **A second call waits only when the old token has run out;** while it works, the second call gives it at once. Otherwise, during an outage of Instagram, every call would wait 30 seconds for the lock and then 30 more for its own refresh.
- **A call that waited, and finds the token still run out,** gets `IntegrationsError::NotRefreshed` and does not try again itself, for the same reason.
- **The new token is written before its time:** when the time cannot be written, the next call refreshes once more; a time without its token would give a token that has run out.
- **A new refresh token in the answer is written too,** as RFC 6749, section 6, asks; Google's sample answer has none. **A refresh does not change the scopes** of the connection.
- **An answer without `access_token` or `expires_in`** is `IntegrationsError::UnexpectedAnswer`, as in `finish`, also while the old token works.
- **`AccessToken` does not print its value in `Debug`.**
- **`Secrets` gets a third function,** `read_secret_of_owner`, the reading at the address `write_secret` writes ([ADR-0009](0009-the-trait-of-secrets.md)); Instagram's refresh reads only the token, Google's the client id, the client secret and the refresh token.
- **The margin and the way to refresh are in the description of the provider** ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)).

## Why

- **Named as in `start` and `finish`:** at 13:30 the application knows Anna and Google, not `9b1c…`, and Anna has one connection through one integration.
- **30 days for Instagram:** a refresh once a month, never on a token a day old, and a loop of background jobs can use the same rule without refreshing every connection every day.
- **On a call:** Google's token runs out every hour, and refreshing tokens nobody uses would be most of the requests; Google's own libraries refresh when the token is about to run out. Instagram's tokens nobody asks for are left to the loop.
- **One call at a time:** one request to the provider, nothing guessed about Instagram, and a lock in the database holds across servers.
- **A refusal leaves the connection:** nothing to build, and Anna mends it by connecting again, under the same id ([ADR-0013](0013-finish.md)).
- **The old token through an outage:** the application keeps working while the token does.
- **Checked by tests,** on a database, with secrets in memory and providers answering from memory that can hold an answer back: a token with six minutes (Google) or 31 days (Instagram) left is read, with nothing sent or written; Google's with four minutes left, or run out two days ago, is refreshed with one `POST` with exactly the four fields, the client secret and the refresh token read, the new token written and living 3,599 seconds, and the next call sends nothing; a new refresh token of Google is written and sent the next time; Instagram's with 21 days left is refreshed with one `GET` with exactly the two fields, no secret of the integration read, living 5,183,944 seconds; another owner, integration and tenant are `NotConnected`, with nothing read or sent; a refusal with `invalid_grant` is an error with four minutes left, writes nothing, leaves the time and the connection, and the next call asks again; with no answer, a `503` and a `429`, Google's old token is given, nothing written and each call tries again; Instagram's too; with no answer and a token run out, the error; an answer without `expires_in` is an error with four minutes left; two calls at once for a token run out send one request, the second waiting for the lock, and both get the new token; while one call waits for Instagram, another gets the old token at once; a call that waited for a refresh that got a `503` is `NotRefreshed`, and sends nothing; a new token that cannot be written leaves the time, and the next call refreshes again. Unit tests: the answers to a refresh of both providers, with and without a new refresh token, an answer without each field, what counts as no answer, the description of each provider, and `Debug` of `AccessToken`.

## Consequences

- **A refresh holds a connection of the pool,** up to 30 seconds of the provider's answer, and so does each call that waits for it; a pool needs room for them.
- **An application that keeps asking for the token of a connection whose access was taken back** sends a request to the provider on each call; it shows "Connect again" instead.
- **An outage of the provider, or an answer the module reads wrongly, is not seen by a call while the old token works,** up to 30 days for Instagram; the loop of background jobs, which refreshes the same tokens, reports its failures to the application ([ADR-0015](0015-the-loop-that-refreshes-tokens.md)).
- **A token nobody asks for is refreshed by that loop:** Instagram's before its 60 days run out, Google's before its refresh token goes unused for six months.
- **A connection without tokens,** after a failure in `finish` ([ADR-0013](0013-finish.md)), gives `IntegrationsError::Secrets` until it is connected again.
