# ADR-0006: What the module knows of a provider grows with its functions: the link to the consent screen, the exchange of a code, the refresh of a token and its revocation, of Google and of Instagram

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/provider.rs`, `src/exchange.rs`)

## Context

- **The providers are a closed list in the module's code** ([ADR-0005](0005-the-providers-are-a-closed-list.md)), so the module itself must know how each one differs.
- **The first function that needs it is `start`,** which builds the link to the consent screen. Exchanging a code for tokens and refreshing them come later, and differ more: Instagram gives no refresh token, but a token of one hour exchanged for one of 60 days, refreshed on its own.
- **What Google and Instagram need in the link differs in four things:** the address, how the scopes are joined, parameters beyond OAuth, and PKCE.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| **A. The description grows with the functions: for now only what `start` needs** | each part is written and tested with the function that uses it | the description is not complete before the last of them |
| **B. The whole description now, with the exchange and the refresh** | one place written once | parts no function uses yet, and decided before the steps that use them |

## Decision

**A** (decided by the maintainer on 2026-11-28: "well, all right"; the exchange of a code added with `finish` on 2026-12-02, [ADR-0013](0013-finish.md), and the refresh of a token with `access_token` on 2026-12-03, [ADR-0014](0014-access-token.md)).

| | Google | Instagram |
|---|---|---|
| address of the consent screen | `https://accounts.google.com/o/oauth2/v2/auth` | `https://www.instagram.com/oauth/authorize` |
| scopes joined with | a space | a comma |
| parameters beyond OAuth | `access_type=offline`, `prompt=consent` | none |
| PKCE | yes | no |
| address of the exchange of a code (`POST`) | `https://oauth2.googleapis.com/token` | `https://api.instagram.com/oauth/access_token` |
| the token of the exchange | lives `expires_in` seconds, with a `refresh_token` | lives an hour, and is exchanged at once with a `GET` of `https://graph.instagram.com/access_token`, `grant_type=ig_exchange_token`, for one of 60 days |
| the scopes consented to, in the answer | `scope`, joined with a space | `permissions`, joined with a comma |
| the reason of a refusal | `{"error":"invalid_grant",…}`, the shape of RFC 6749, section 5.2; Google's page shows no sample | `{"error_type":"OAuthException",…}`, and `{"error":{"type":"OAuthException",…}}` for the exchange for 60 days, and, unseen, for the refresh |
| the refresh of an access token | a `POST` of `https://oauth2.googleapis.com/token` with `grant_type=refresh_token`, the refresh token, the client id and the client secret | a `GET` of `https://graph.instagram.com/refresh_access_token` with `grant_type=ig_refresh_token` and the token itself, only one at least 24 hours old and not run out |
| refreshed when it has less left than | five minutes | 30 days |
| the revocation of a token, on disconnecting | a `POST` of `https://oauth2.googleapis.com/revoke` with `token`, the refresh token | none in its documentation: the token is only forgotten |
| refreshed by the loop of background jobs, nobody asking | from 150 to 180 days after its access token ran out: a refresh token unused for six months stops working | in its last 30 days, before it runs out |
| the answer to a refresh | `access_token`, `expires_in`, `scope`, `token_type`; a new `refresh_token`, if one comes, replaces the old | `access_token`, `token_type`, `expires_in`, a token of 60 days from the refresh |

- **`Description` is internal to the crate,** given by `Provider::description`, and the application does not see it. It holds the addresses; how each answer is read is in `src/exchange.rs`.
- **`start` builds the link from it** ([ADR-0010](0010-start.md)), **`finish` exchanges the code** ([ADR-0013](0013-finish.md)), **`access_token` refreshes the token** ([ADR-0014](0014-access-token.md)), and so does **the loop of background jobs** ([ADR-0015](0015-the-loop-that-refreshes-tokens.md)); **`disconnect` revokes it** ([ADR-0016](0016-disconnect.md)).
- **Instagram's answer to the exchange of a code is read as its documentation shows it,** `{"data":[{"access_token":…,"user_id":…,"permissions":"…"}]}`, and also as a flat object without `data`, with the permissions as a list too: no real answer was seen, and the documentation's sample may differ from it. Its `user_id` is not read.

## Why

- **Google gives a refresh token only with `access_type=offline`,** and only when it shows the consent screen; `prompt=consent` shows it also to a person who consented before, e.g. one who connects again after disconnecting, who would otherwise get no refresh token.
- **Instagram's documentation says** "a comma-separated or URL-encoded space-separated list of permissions" and uses commas in its examples; it names PKCE neither in the link nor in the exchange of the code (read on 2026-11-28).
- **Google supports PKCE for web server applications,** and with it a stolen code is of no use without the verifier.
- **Read in the documentation on 2026-12-02:** Google's answer has `access_token`, `expires_in`, `refresh_token` (only with `access_type=offline`), `scope` ("a list of space-delimited, case-sensitive strings") and `token_type`, and "your application should ignore any unrecognized fields"; Instagram's code "is valid for 1 hour and can only be used once", its sample of a refusal is `{"error_type":"OAuthException","code":400,"error_message":"Matching code was not found or was already used"}`, and the exchange for 60 days answers `access_token`, `token_type` and `expires_in`, "number of seconds until token expires". Instagram's sample sends the code with `curl -F`; the module sends a form `application/x-www-form-urlencoded`, as RFC 6749 asks of a request to the address of tokens.
- **Read in the documentation on 2026-12-02 and 2026-12-03:** Instagram's long-lived token is "valid for 60 days" and is refreshed when it "is at least 24 hours old" and not expired, with a `GET` of `refresh_access_token` and `grant_type=ig_refresh_token`, giving `access_token`, `token_type` and `expires_in`, valid "60 days from the date at which they are refreshed"; Google refreshes with a `POST` of `https://oauth2.googleapis.com/token`, `application/x-www-form-urlencoded`, with `client_id`, `client_secret`, `grant_type=refresh_token` and `refresh_token`, and its sample answer has `access_token`, `expires_in`, `token_type` and `scope`, without a refresh token. RFC 6749, section 6: the server "MAY issue a new refresh token", and the client then discards the old one.
- **Checked by tests:** the description of each provider has the values of the table; the answers of each are read as above, also Instagram's flat one, and an answer without a field the module needs names the field; the answers to a refresh of both, with and without a new refresh token.

## Consequences

- **A person who connects Google sees the consent screen every time,** also when connecting again.
- **A connection nobody asks for stays alive** through the loop of background jobs ([ADR-0015](0015-the-loop-that-refreshes-tokens.md)).
- **Whether Instagram takes the form encoded as `application/x-www-form-urlencoded`,** and answers as its documentation shows, is first seen with a real application of Instagram.
