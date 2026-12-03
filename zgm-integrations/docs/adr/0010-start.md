# ADR-0010: `start`, on one integration, takes the owner and the scopes as plain text, refuses an empty list, writes a note with a new state and PKCE verifier and gives the link to the consent screen

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/integration_scope.rs`, `src/link.rs`, `IntegrationScope`, `TenantScope::integration_id`, `repository::select_client`, `repository::insert_authorization`, `IntegrationsError::{NoSuchIntegration, NoScopes, UnknownProvider, NoRandomness}`, `tests/start.rs`)

## Context

- **A person connects through one integration the application names,** e.g. Anna through the application's Google client `7f3a…` ([ADR-0002](0002-the-oauth-clients-table.md)).
- **The link to the consent screen is built by the module,** from the address the module knows of the provider ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)), the client id and the redirect URI from the secrets ([ADR-0009](0009-the-trait-of-secrets.md)), the scopes the application asks for, and a state and a PKCE verifier nobody can guess. The provider is not asked: its page reads the link when Anna's browser opens it.
- **A note keeps what the way back needs,** for ten minutes ([ADR-0007](0007-the-oauth-authorizations-table.md)).
- **The scopes are the provider's own words,** e.g. `https://www.googleapis.com/auth/drive.file` or `instagram_business_basic`. Google has hundreds of them, for Drive, Gmail, Calendar, YouTube, Ads and more, and adds new ones; the module itself calls none of those services.
- **Without a scope Google shows a page of an error,** "Missing required parameter: scope", in place of the consent screen.

## Options considered

**What the scopes are:**

| Option | Pros | Cons |
|---|---|---|
| **A. Plain text, given by the application at every `start`** | a new scope needs no new version of the module | a wrong word is refused only by the provider, on its consent screen ("invalid_scope") |
| **B. An enum of every scope in the module,** e.g. `GoogleScope::DriveFile` | a wrong word does not compile | hundreds of them, and every new one a new version of a module that does not use them |

**An empty list of scopes:**

| Option | Pros | Cons |
|---|---|---|
| **A. `start` refuses it at once, and writes nothing** | the developer sees the mistake in their own tests | none found |
| **B. The module passes it on** | nothing to check | Anna sees a page of an error at Google |

## Decision

**Scopes: A. Empty: A** (decided by the maintainer on 2026-11-28: having proposed B, "a predefined enum in the module with all the possible permissions, maybe, or not?", then "ok, then let it be plain text"; "ok A"; on the whole shape "ok, it is ok").

```rust
let link: String = in_app
    .integration_id(google.id)          // e.g. 7f3a…, the application's Google client
    .start()
    .owner_id(anna_id)
    .scopes(["https://www.googleapis.com/auth/drive.file"])
    .call()
    .await?;                            // the application sends Anna's browser there
```

In order:

1. **No scope:** `IntegrationsError::NoScopes`.
2. **The integration of the tenant is read;** one the tenant does not have, also one of another tenant, is `IntegrationsError::NoSuchIntegration`, and no secret is read.
3. **A provider the module does not know in the row,** which only SQL by hand can write, is `IntegrationsError::UnknownProvider(word)`, as `UnknownState` in `zgm-iam`.
4. **The client id and the redirect URI are read through `Secrets`,** without holding a connection of the pool; an error is `IntegrationsError::Secrets`.
5. **The state, and for a provider with PKCE the verifier, are 32 bytes from the randomness of the operating system each,** written in the URL-safe alphabet of base64 without padding: 43 characters, the length RFC 7636 recommends. The challenge is the SHA-256 of the verifier in the same alphabet, method `S256`. No random bytes is `IntegrationsError::NoRandomness`.
6. **The note is written,** with the tenant, the integration, the owner, the state, the verifier, the scopes as given, and `expires_at` ten minutes after the moment of the statement, by the clock of the database.
7. **The link is the address of the consent screen with a query:** `client_id`, `redirect_uri`, `response_type=code`, `scope` joined with the provider's separator, `state`, with PKCE `code_challenge` and `code_challenge_method=S256`, and the provider's own parameters, e.g. `access_type=offline` and `prompt=consent` for Google; every value encoded as a query of a URL.

Nothing is written when any of 1–5 fails. The scopes are not checked beyond the empty list.

New dependencies, pinned to versions already in `Cargo.lock`, with no advisory in OSV on 2026-11-28: `async-trait =0.1.92` (the same as in `zgm-iam`), `getrandom =0.4.3`, `sha2 =0.11.1` (not 0.11.2, released three days before), `base64 =0.23.1` and `url =2.5.9`.

## Why

- **Plain text:** the module only carries the scopes into the link and the note, and the application knows what it will do with the connection.
- **The empty list refused:** the mistake is the developer's, and is better seen in their tests than by Anna at Google.
- **Random bytes of the operating system, not a generator seeded once:** whoever guesses a state could pass their own code off as Anna's, and whoever guesses a verifier could use a stolen code.
- **No connection held while the secrets are read:** the bridge may call a service over the network.
- **Checked by tests,** on a database, with secrets kept in memory: for Google, the note has the tenant, the integration, the owner, the scopes, a state and a verifier of 43 characters and ten minutes of life, and the link has exactly the nine parameters, its challenge the SHA-256 of the verifier, its state that of the note, its scopes joined with a space; only the client id and the redirect URI are read, in the tenant of the integration; for Instagram, the scopes are joined with a comma, the note has no verifier, and the link only the five parameters of OAuth; two starts have two states and two verifiers; no scope, an integration that does not exist, one of another tenant, a secret that cannot be read and an unknown provider each write nothing, and the first three and the last read no secret; without the tables it is an error of the database. Unit tests: the challenge of the verifier of RFC 7636, appendix B, is the one the RFC gives; a random text is 43 characters of the alphabet and never the same twice; every provider is read back from its word.

## Consequences

- **A wrong scope is seen only on the consent screen,** as Google's or Instagram's error.
- **Every `start` writes a note,** also when the person never comes back; the loop deletes it ([ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md)).
- **The link is text;** the application sends the browser there, e.g. with a redirect or a link in its front end.
