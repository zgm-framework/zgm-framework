# Architecture decision records of `zgm-integrations`

Every choice of a concrete solution in this crate has a record here: the context, the options considered with their pros and cons, the decision, and why. A record describes the decision in force today; when a decision changes, its record is rewritten, so there is no trail of superseded records to read through.

A few things that help when reading them:

- **"The maintainer"** is the author of the crate, who makes the decisions.
- **`zgm-limits`** and **`zgm-settings`** are other crates of this repository, **`zgm-iam`** a module of it still being built, **`zgm-http-client`** an HTTP client of it still being built, and **`zgm-credentials`** a module of secrets outside it. This crate follows their patterns and depends on none of them.
- **Anna of the company Kowalski** stands for a person who connects an account; **the application** is what uses the module, e.g. one that lets Anna connect her Instagram.

| No. | Decision | Status | Date |
|---|---|---|---|
| [0001](0001-credentials-kept-by-another-module.md) | The module keeps no credentials: they lie in a module of credentials, reached through a narrow trait; a client holds the UUIDs of its three secrets, and a connection is the owner of its tokens | accepted | 2026-11-28 |
| [0002](0002-the-oauth-clients-table.md) | `oauth_clients`: one row per client, `id` (UUID v7), `tenant_id`, `provider`, the UUIDs of its three secrets and two dates; a client every company shares lies under a tenant of the application; several clients of one provider in a tenant are allowed | accepted | 2026-11-28 |
| [0003](0003-the-module-runs-its-migrations.md) | The `migrate` function creates the module's tables, and the migration history lives in the module's schema | accepted | 2026-11-28 |
| [0004](0004-add-client.md) | `Integrations` is built on a pool, a tenant is chosen with `tenant_id`, and `add_client` writes a client with the UUIDs of its three secrets, without checking them | accepted | 2026-11-28 |
| [0005](0005-the-providers-are-a-closed-list.md) | The providers are a closed list in the module's code, `Provider::Google` and `Provider::Instagram` for now | accepted | 2026-11-28 |
| [0006](0006-what-the-module-knows-of-a-provider.md) | What the module knows of a provider grows with its functions: the link to the consent screen, the exchange of a code, the refresh of a token and its revocation, of Google and of Instagram | accepted | 2026-11-28 |
| [0007](0007-the-oauth-authorizations-table.md) | `oauth_authorizations`: a note from `start` to `finish`, with the integration, the owner, the state and the PKCE verifier in the clear, the scopes and a time of ten minutes; the loop of background jobs deletes the notes nobody came back for | accepted | 2026-11-28 |
| [0008](0008-the-loop-that-deletes-expired-authorizations.md) | A loop of the module, started by a required builder step, deletes every two minutes the notes whose time has run out, in every tenant, in batches of 100 with a pause of 300 ms, as in `zgm-iam` | accepted | 2026-11-28 |
| [0009](0009-the-trait-of-secrets.md) | The trait `Secrets`, given once to the builder, has four general functions: the value of the secret with a UUID in a tenant, the writing and the reading of a machine secret at its address, and the deleting of the machine secrets of an owner | accepted | 2026-11-28 |
| [0010](0010-start.md) | `start`, on one integration, takes the owner and the scopes as plain text, refuses an empty list, writes a note with a new state and PKCE verifier and gives the link to the consent screen | accepted | 2026-11-28 |
| [0011](0011-the-oauth-connections-table.md) | `oauth_connections`: one connection of an owner through an integration, with the scopes the person consented to and the time of the access token; its tokens lie in the module of credentials, and an integration with connections is not deleted | accepted | 2026-11-28 |
| [0012](0012-the-trait-of-http.md) | The module sends no request itself: the application gives the builder a trait `Http` with `post_form` and `get`, which gives back every answer, and the module keeps a limit of time of its own | accepted | 2026-12-02 |
| [0013](0013-finish.md) | `finish`, on one integration with the owner who came back, takes the note by its state, exchanges the code, writes the connection and then its tokens; on "Cancel" it is not called, and Instagram's token of an hour is exchanged for one of 60 days in it | accepted | 2026-12-02 |
| [0014](0014-access-token.md) | `access_token`, on one integration with an owner, gives a valid access token, refreshed first when it has less than five minutes (Google) or 30 days (Instagram) left, by one call at a time | accepted | 2026-12-03 |
| [0015](0015-the-loop-that-refreshes-tokens.md) | A second loop of background jobs refreshes, once a day, the tokens nobody asks for: Instagram's in their last 30 days, Google's unused for five months until six; a connection it cannot refresh goes to the application's function with itself | accepted | 2026-12-03 |
| [0016](0016-disconnect.md) | `disconnect`, on one integration with an owner, revokes the access at Google, then deletes the tokens and the connection; with no answer of Google it deletes nothing, and an owner with no connection is not an error | accepted | 2026-12-03 |
