# ADR-0013: `finish`, on one integration with the owner who came back, takes the note by its state, exchanges the code, writes the connection and then its tokens; on "Cancel" it is not called, and Instagram's token of an hour is exchanged for one of 60 days in it

> **Status:** accepted
> **Date:** 2026-12-02
> **Applies to:** `zgm-integrations` (`IntegrationScope::finish`, `src/exchange.rs`, `src/oauth_connection.rs`, `OAuthConnection`, `repository::take_authorization`, `repository::upsert_connection`, `IntegrationsError::{NoSuchAuthorization, ProviderRefused, UnexpectedAnswer}`, `tests/finish.rs`)

## Context

- **At 12:00 Anna clicks "Connect Google",** and `start` writes a note and gives the link ([ADR-0010](0010-start.md)). **At 12:01 she clicks "Allow",** and Google sends her browser back to the redirect URI with `?code=4/0Ab…&state=…`: the application has a code and a state, and the note says the rest ([ADR-0007](0007-the-oauth-authorizations-table.md)).
- **The code is exchanged for tokens at the provider,** with the client secret ([ADR-0012](0012-the-trait-of-http.md)). A code works once; Instagram's "is valid for 1 hour and can only be used once".
- **The connection is a row of the module** ([ADR-0011](0011-the-oauth-connections-table.md)), one for an owner through an integration, **and its tokens lie in the module of credentials** with the row as their owner ([ADR-0009](0009-the-trait-of-secrets.md)). Between those two writes is the exchange over the network, so they are not in one transaction (decided by the maintainer on 2026-11-28).
- **RFC 6749, section 10.12, asks that the way back be bound to the person signed in** in the browser. A state that leaks, e.g. from Anna's address bar, could otherwise be sent by someone else with a code of their own; Google's PKCE stops that code, Instagram has no PKCE.
- **When Anna clicks "Cancel",** the provider sends her back with no code, e.g. `?error=access_denied&state=…`.
- **Instagram's token of the exchange lives an hour;** a `GET` exchanges it for one of 60 days ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)).

## Options considered

**What the application gives `finish`:**

| Option | Pros | Cons |
|---|---|---|
| **A. `integrations.finish().state(s).code(c)`: everything from the note** | the application needs to know nothing on the way back | a leaked state with someone else's code would connect their Instagram as Anna's |
| **B. As `start`: `in_app.integration_id(google.id).finish().owner_id(anna_id).state(s).code(c)`, and the note must be of this tenant, integration and owner** | the way back is bound to the person signed in, as the RFC asks; the call looks like `start` | the application knows on the way back which integration it is, e.g. from a redirect URI of each integration, `/back/google` |

**Which is written first, the connection or its tokens:**

| Option | What stays after a failure between them |
|---|---|
| **A. The connection, then its tokens** | a connection without tokens: its first use fails, and disconnecting deletes it |
| **B. The tokens, then the connection** | tokens with no connection, valid at Google, that nothing ever deletes |

**"Cancel":**

| Option | Pros | Cons |
|---|---|---|
| **A. The application sees no code, does not call `finish`, and shows "Not connected"; the loop deletes the note** | nothing to build | the note waits up to twelve minutes |
| **B. A function `cancel().state(s)` that deletes the note at once** | the note goes at once | one more function, for a note with nothing in it to connect an account with |

**Instagram's token of 60 days:**

| Option | Pros | Cons |
|---|---|---|
| **A. In `finish`, right after the exchange of the code** | a connection with Instagram works from the start; the step of Instagram's refresh only refreshes | `get` joins the trait now |
| **B. With the refresh of Instagram's tokens, a later step** | a smaller step now | until then a connection with Instagram stops after an hour |

## Decision

**B, A, A, A** (decided by the maintainer on 2026-12-02: "well then B"; "well then A"; "A"; "A"; on the whole shape, with the details chosen by Claude below, "ok").

```rust
let connection: OAuthConnection = in_app
    .integration_id(google.id)          // 7f3a…, from the redirect URI the browser came back to
    .finish()
    .owner_id(anna_id)                  // who is signed in, by the application
    .state(state)                       // ?state=…
    .code(code)                         // ?code=…
    .call()
    .await?;
// connection.id = 9b1c…, connection.scopes = what Anna consented to
```

In order, each step on its own:

1. **The note is taken in one statement,** a `DELETE … RETURNING` joined with its integration, only when its state, tenant, integration and owner are those given and its ten minutes have not run out. Otherwise `IntegrationsError::NoSuchAuthorization`, and nothing is deleted, read or sent: a state of Anna's that someone else sends leaves her note to her. A state is taken once.
2. **The client id, the client secret and the redirect URI are read** through `Secrets`.
3. **The code is exchanged** through `Http`: `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id`, `client_secret`, and `code_verifier` with the verifier of the note, if it has one. For Instagram, the token is exchanged at once for one of 60 days. Each request waits 30 seconds at most, and none is sent again.
4. **The connection is written,** or the one the owner has through the integration gets the new scopes and time of its token, and keeps its id.
5. **The tokens are written** through `Secrets`, with `oauth_connection` and the id of the connection as their owner: `access_token`, and `refresh_token` for Google.

Details chosen by Claude, in the shape the maintainer accepted:

- **One error for every note not found,** `NoSuchAuthorization`, without saying whether the state is unknown, used, of someone else or late.
- **A refusal of the provider,** any status but `2xx`, is `IntegrationsError::ProviderRefused { status, error }`, where `error` is the provider's short word, e.g. `invalid_grant` or `OAuthException`; the rest of its answer is not kept.
- **An answer of success without what the module needs** is `IntegrationsError::UnexpectedAnswer(field)`, naming the field and never a value: no `access_token`, `expires_in` or `scope` of Google, and also no `refresh_token`, without which the connection would stop after an hour; no `access_token` or `permissions` of Instagram.
- **The time of the access token is the clock of the database plus `expires_in`** of the answer, as with the time of a note.
- **The id of the person at the provider,** e.g. Instagram's `user_id`, is not read: it would say whose the connection is.
- **`finish` gives the connection as `OAuthConnection`:** its id, tenant, integration, owner and scopes. Not the time of its token: the module has no type of dates, and the application does not need it yet (chosen while building).

## Why

- **The owner given by the application:** whoever comes back with Anna's state must be Anna signed in, or the module refuses, and a state sent by someone else does not spend her note.
- **The connection before its tokens:** a connection that does not work is better than a key to Anna's Drive that nobody owns. Connecting again mends either: the same row, the same addresses of the tokens.
- **"Cancel" without a function:** the note holds nothing to connect an account with, and the loop deletes it anyway.
- **60 days in `finish`:** a connection that lives an hour is of no use, and the exchange is part of finishing it. When the second exchange fails, nothing is written yet.
- **Checked by tests,** on a database, with secrets in memory and providers answering from memory: Google's `finish` sends one `POST` with exactly the six fields and the verifier of the note, writes one connection with the scopes Google gave back, fewer than were asked for, and an access token living 3,599 seconds, then `access_token` and `refresh_token` with the connection as their owner, reads the three secrets in the tenant of the integration, and leaves no note; Instagram's sends a `POST` without a verifier, then a `GET` with the token of an hour, writes only the token of 60 days, living 5,183,944 seconds, and the id of the person at Instagram is nowhere in the row; connecting again keeps the id and replaces the scopes, the time and the tokens; another owner, another integration, another tenant and an unknown state are each `NoSuchAuthorization`, with nothing sent or read and Anna's note kept for her; a state is taken once, and not after its time; a refusal of Google is `ProviderRefused` with `invalid_grant`, writes nothing and leaves no note; Google's answer without a refresh token, and a refused exchange for 60 days, write nothing; a provider that cannot be reached is `Http`, sent once; a secret that cannot be read sends nothing; tokens that cannot be written leave the connection, and connecting again writes them under the same id; an unknown provider reads and sends nothing. Unit tests: the answers of Google and of Instagram, as its documentation shows it and flat, an answer without each field, the reasons of refusals in the three shapes, an answer of success that is not JSON, and the limit of 30 seconds.

## Consequences

- **The application gives each integration its own redirect URI,** e.g. `/back/google` and `/back/instagram`, or otherwise knows on the way back which one it is, and who is signed in.
- **On a way back without a code the application does not call `finish`.**
- **After any failure the person clicks "Connect" again:** the note is gone after step 1.
- **A connection may be without tokens** after a failure between steps 4 and 5, until connected again or disconnected; `access_token` gives `IntegrationsError::Secrets` there ([ADR-0014](0014-access-token.md)).
- **What Instagram really answers is first seen with a real application of Instagram** ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)).
