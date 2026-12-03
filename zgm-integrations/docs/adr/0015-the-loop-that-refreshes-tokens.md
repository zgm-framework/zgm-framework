# ADR-0015: A second loop of background jobs refreshes, once a day, the tokens nobody asks for: Instagram's in their last 30 days, Google's unused for five months until six; a connection it cannot refresh goes to the application's function with itself

> **Status:** accepted
> **Date:** 2026-12-03
> **Applies to:** `zgm-integrations` (`src/jobs.rs`, `Job::RefreshTokens`, `JobError::connection`, `src/refresh.rs`, `src/provider.rs`, `Provider::ALL`, `repository::select_connections_to_keep_alive`, `Integrations::builder`, `tests/refreshing_tokens.rs`, `tests/common/mod.rs`)

## Context

- **`access_token` refreshes a token only when the application asks for it** ([ADR-0014](0014-access-token.md)). Kowalski connects Instagram on 2 December, and the application publishes nothing until April: the token runs out on 31 January, and "Tokens that have not been refreshed in 60 days will expire and can no longer be refreshed" (Meta's documentation, read on 2026-12-02).
- **Google's refresh token dies unused too:** "A refresh token might stop working for one of these reasons: … The refresh token has not been used for six months." (Google's documentation, read on 2026-12-03). E.g. Kowalski connects Drive in December for a report made once a year.
- **The module has a loop of background jobs,** started by a required builder step, which deletes the notes nobody came back for every two minutes and gives a job that fails to the application's function as a `JobError` ([ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md)).
- **A connection may be past saving,** e.g. Kowalski took the access back in the settings of his Instagram: every refresh is refused until the token runs out.
- **The application names a connection by its integration and owner,** not by its id ([ADR-0014](0014-access-token.md)).

## Options considered

**Which tokens the loop refreshes:**

| Option | In the next December, for Kowalski's Drive used once a year |
|---|---|
| **A. Only Instagram's** | from June Google takes the refresh token no more: `invalid_grant`, and Anna connects again |
| **B. Instagram's, and Google's unused for five months: one request for a connection every five months** | it works |

**How often:**

| Option | For Kowalski's connection, refused for its last 29 days |
|---|---|
| **A. Every two minutes, with the deleting of notes** | about 21,000 refusals of Instagram, and as many errors for the application |
| **B. Once a day, at once when the application starts, then every 24 hours** | at most 29 refusals, one a day |

**What the loop tells the application of a connection it cannot refresh:**

| Option | What the application can do |
|---|---|
| **A. An error for each connection, with its tenant, integration and owner** | ask Anna at once to connect Instagram again, before anything stops working |
| **B. One error for each pass: "3 of 120 refreshes failed"** | write it to the log, not knowing whose connections they are |
| **C. Nothing** | learn of it when it asks for the token |

## Decision

**B, B, A** (decided by the maintainer on 2026-12-03: "well then B"; "well then B"; "A"; on the whole shape, with the details chosen by Claude below, "ok").

```rust
let integrations = Integrations::builder()
    .pool(pool)
    .secrets(app_secrets)
    .http(app_http)
    .run_jobs_in_background(|error: JobError| {
        if let Some(connection) = &error.connection {
            // e.g. ask connection.owner_id to connect connection.integration_id again
        }
        eprintln!("{}: {}", error.job, error.error);
    })
    .build();
```

- **`Job::RefreshTokens`, printed as `refresh_tokens`,** joins `Job`: an application that matches on `Job` gets an error of the compiler until it adds it, as [ADR-0008](0008-the-loop-that-deletes-expired-authorizations.md) meant.
- **`JobError` gets `connection: Option<OAuthConnection>`:** the connection whose token could not be refreshed, with its id, tenant, integration, owner and scopes; `None` for an error of a whole pass, e.g. of the database.
- **The windows, by the clock of the database:** Instagram's token is refreshed in its last 30 days, before it runs out; Google's from 150 to 180 days after its access token ran out, that is, a connection unused for five months, until six. Outside its window the loop leaves a connection, too early or too late to save, so one past saving gets one attempt a day for 30 days, and no more.
- **Each connection is refreshed as by `access_token`:** in a transaction that locks it without waiting, through the same code ([ADR-0014](0014-access-token.md)). One that a call of the application holds, or one refreshed since it was read, is left.
- **A connection that fails is reported with itself, and the pass goes on;** a batch that cannot be read is reported without a connection, and ends the pass.

Details chosen by Claude, in the shape the maintainer accepted:

- **A loop of its own,** a second task beside the one that deletes notes, with a pass at once and one every 24 hours: a long pass, a request to a provider for each connection, does not hold the deleting back. Both tasks end with the last clone of `Integrations`.
- **Batches of 100 with a pause of 300 ms,** the providers in turn, Google first, and the connections in the order of their ids, each batch after the last id of the one before: every connection is tried once in a pass, also one that fails. Not in the order of the time of their tokens: the module reads no dates, having no type for them.
- **No index on the time of the token:** the query runs once a day.
- **The windows are in the description of each provider** ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)), beside the margin of `access_token`.

## Why

- **Google too:** a few requests a year for a connection, and no connection dies only because nobody used it.
- **Once a day:** a window is a month wide, so a day late changes nothing, and a connection past saving costs one request a day, not one every two minutes.
- **An error for each connection, named as the application names it:** the application can act on it before Anna finds her connection broken.
- **The same code as `access_token`:** one way to refresh, one lock, and a call and the loop never refresh the same token at once.
- **Checked by tests,** on a database, with the connections and their tokens written by hand before the module is built, as `build()` runs a pass at once, secrets in memory and providers answering from memory: of Instagram's connections with 21 days, 31 days and one run out a day ago, only the first is refreshed, with one `GET` with its token, and lives 60 days; of Google's unused for 151, 149 and 181 days, only the first, with one `POST` with its refresh token and the secrets of the integration; a refusal of Instagram for Anna's connection is one `JobError` of `RefreshTokens` with `ProviderRefused` and her connection, her token and its time stay, and Bob's is refreshed after it; a connection a call of the application holds is left, and the next one refreshed; on a closed pool, with the clock of `tokio` paused, the loop reports a database error without a connection at once, not again within 23 hours while notes are tried every two minutes, and again at 24 hours. The tests of the loop that deletes notes count only its own errors now, and see neither loop pass after the last clone is dropped, even after 75 hours. A unit test checks that the job prints as its name, and the description of each provider its window.

## Consequences

- **Every application gets a request to a provider for each connection nobody uses,** once a month for Instagram and once every five months for Google.
- **A connection past saving gives one `JobError` a day,** for up to 30 days, then none: the application asks its owner to connect again, or disconnects it.
- **With several servers of the application, each runs the loop:** a token one refreshes, the others leave, but a connection past saving gets an attempt a day from each.
- **A pass waits up to 30 seconds for each provider that does not answer,** one connection after another; with many connections and a provider down, the pass is long, and the next one still comes 24 hours after it ends.
- **An application that starts many times a day runs a pass each time,** as the first comes at once.
