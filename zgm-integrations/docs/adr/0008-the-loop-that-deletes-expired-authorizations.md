# ADR-0008: A loop of the module, started by a required builder step, deletes every two minutes the notes of authorizations whose time has run out, in every tenant, in batches of 100 with a pause of 300 ms, as in `zgm-iam`

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/jobs.rs`, `Job`, `JobError`, `Integrations::builder`, `repository::delete_expired_authorizations`, the index `oauth_authorizations_expires_at_idx`, `tests/deleting_expired_authorizations.rs`)

## Context

- **A note of an authorization lives ten minutes** ([ADR-0007](0007-the-oauth-authorizations-table.md)), e.g. Anna clicks "Connect Google" at 12:00 and closes the tab; at 12:10 `finish` refuses her note, and nobody needs it any more.
- **Many notes can be left at once,** e.g. a bot opens 50,000 links to Google at 12:00 and finishes none.
- **The repository has one pattern for periodic jobs:** the module runs them itself, in a loop started by a required step of its builder ([ADR-0015 of `zgm-limits`](../../../zgm-limits/docs/adr/0015-cleanup-in-a-job-loop.md)). In `zgm-iam` it passes every two minutes and deletes in batches of 100 with a pause of 300 ms between full batches; `zgm-limits` measured there that a batch of 1,000 scattered rows held them for 1–2 seconds, and that without the pause a large backlog slowed the other queries down.
- **`expires_at` is written and compared by the clock of the database.**

## Options considered

**How often the loop passes,** e.g. Anna's note runs out at 12:10:

| Option | Pros | Cons |
|---|---|---|
| **A. Every 2 minutes, as in `zgm-iam`** | the note is gone by 12:12 | a pass every 2 minutes; one with nothing to delete is a short query on an index |
| **B. Every hour** | fewer passes | a note nobody can use stays until 13:10 |

**How many notes go at once,** e.g. the bot's 50,000:

| Option | Pros | Cons |
|---|---|---|
| **A. Batches of 100 with a pause of 300 ms, as in `zgm-iam`** | measured in `zgm-limits` under load; the backlog goes in about 3 minutes, and the database answers other queries meanwhile | a backlog takes several batches |
| **B. All in one statement** | simpler | one statement holds 50,000 rows and can slow the other queries down |

## Decision

**How often: A. How many: A** (decided by the maintainer on 2026-11-28: "A", "A"; on the rest of the shape, taken from `zgm-iam`, "ok").

```rust
let integrations = Integrations::builder()
    .pool(pool)
    .secrets(app_secrets)   // ADR-0009
    .http(app_http)         // ADR-0012
    .run_jobs_in_background(|error: JobError| eprintln!("{}: {}", error.job, error.error))
    .build();
```

- **`.run_jobs_in_background(on_error)` is a required builder step.** Without it the code does not compile. `build()` starts the loop with `tokio::spawn`, and is not `async`.
- **The loop makes its first pass at once, and then one every 2 minutes.**
- **A pass deletes batches of at most 100 notes whose `expires_at` has come, by the clock of the database, in every tenant.** After a full batch it waits 300 ms and takes the next one; a batch that is not full ends the pass. There is no limit of notes per pass.
- **2 minutes, 100 notes and 300 ms are constants of the module,** not builder settings.
- **One statement deletes a batch:** `DELETE … WHERE ctid = ANY(ARRAY(SELECT ctid … WHERE expires_at <= statement_timestamp() ORDER BY expires_at LIMIT 100 FOR UPDATE SKIP LOCKED))`, as in `zgm-iam`. `SKIP LOCKED` lets several copies of the application delete at once without waiting for each other.
- **No margin after the time:** it is written and compared by the same clock, that of the database.
- **An error goes to `on_error(JobError { job, error, connection })`** and does not stop the loop; a panic in `on_error` does not either. The job here is `DeleteExpiredAuthorizations`, printed as `delete_expired_authorizations` by a `Display` of the module, without `strum`, and its errors have no `connection`; `Job` has also `RefreshTokens` ([ADR-0015](0015-the-loop-that-refreshes-tokens.md)). The module logs nothing itself.
- **The loop ends with the last clone of `Integrations`,** whose clones share a handle that aborts its task, and that of the loop that refreshes tokens, when it is dropped; the loops' own copies do not hold it. A `TenantScope` holds a clone too.
- **`tokio` becomes a dependency of the module,** at the version the tests used, `=1.54.1`, with only `rt` and `time`.

## Why

- **The same loop as `zgm-iam`,** whose numbers come from `zgm-limits`: a batch of 100 holds its rows for a fraction of a second, and the pause keeps the bot's 50,000 notes to about 300 a second.
- **Every two minutes:** a note nobody can use does not stay for an hour, and a pass with nothing to delete reads the index of `expires_at` only.
- **In every tenant:** the job is of the module itself, and reads and gives back nothing about any tenant.
- **A loop for each job:** the refreshing of tokens, once a day, became another `Job` with a loop of its own beside this one ([ADR-0015](0015-the-loop-that-refreshes-tokens.md)), so that its long pass, a request to a provider for each connection, does not hold the deleting of notes back.
- **Checked by tests** in `tests/deleting_expired_authorizations.rs`, on a database, with the notes written by hand before the module is built, as `build()` runs a pass at once: a note whose time ran out is gone, under the tenant of the application and under Kowalski, and one still waiting stays; one pass deletes 250 notes, more than two batches; on a closed pool, with the clock of `tokio` paused, every one of four passes goes to `on_error` as `DeleteExpiredAuthorizations` with a database error, though `on_error` panics; the loop goes on while a `TenantScope` holds a clone, and neither loop passes any more once the last clone is dropped, even after 75 hours. A test in the documentation checks that the module does not build without `run_jobs_in_background`, and a unit test that the job prints as its name.

## Consequences

- **`build()` called outside a `tokio` runtime panics.**
- **A note is gone at most about two minutes after its time,** later when a backlog of more than about 36,000 notes in two minutes is being worked through.
- **Every test that builds `Integrations` starts the loop,** as an application does; on its own database it finds nothing to delete unless the test wrote a note whose time ran out.
