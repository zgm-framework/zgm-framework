# ADR-0008: A request asks for tries more with `.retry(Retry::times(n))`, and is sent again only when the server surely did not do it, or on the statuses it names, after pauses that double and are spread at random, and after a `Retry-After` of up to 10 seconds

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/retry.rs`, `src/client.rs`, `src/tests/retry.rs`, `src/tests/server.rs`)

## Context

- **A request fails at times when the server would have taken it a moment later,** e.g. Kowalski's webhook answers `503` while it restarts.
- **What matters is whether the server may already have done it:** a second try then does it twice, e.g. Kowalski gets Anna's lead twice, and Google's `code`, which works once, gives `invalid_grant`.

| What happened | Could the server have done it? |
|---|---|
| The client could not connect: no answer of DNS, the connection refused, the greeting of TLS failed | No, nothing reached it |
| An answer of `429`, too many requests, or `503`, unavailable | No, the server says it did not take it |
| An answer of `500`, `502` or `504` | Maybe |
| The whole request ran out of time, or the connection broke after it was sent | Maybe |

- **A server may say how long to wait,** with `429` or `503`, e.g. `Retry-After: 30`, in seconds, or as a date.
- **The maintainer asked for an API convenient for retrying from the start,** off unless a request asks for it ([ADR-0001](0001-a-client-of-its-own-over-reqwest.md)).

## Options considered

**What is sent again:**

| Option | Pros | Cons |
|---|---|---|
| **A. Only what the server surely did not do (the first two rows)** | nothing is done twice | a `500` of a webhook that is down for a moment is not tried again |
| **B. Everything** | the most tries succeed | done twice, e.g. a lead twice |
| **C. As A, and the caller may add statuses, e.g. `500`, `502`, `504`, when the other end bears a request done twice** | safe by default, and a webhook tries a `500` again too | one setting more |

**The pauses between tries:**

| Option | Pros | Cons |
|---|---|---|
| **A. Fixed, e.g. always 1 s** | simple | a server just coming up gets tries in an even beat; ten servers of leads.run come back at the same moment |
| **B. Each twice as long as the one before, spread at random: 0.25–0.5 s, then 0.5–1 s, then 1–2 s** | the server has more and more time to come up; the spread keeps ten servers from coming back at once | a wait is not known to the millisecond |

**`Retry-After`:**

| Option | Pros | Cons |
|---|---|---|
| **A. Left aside, the client's own pauses** | simple | the client comes back too early, gets `429` again, and spends its tries |
| **B. Always waited for** | polite to the server | `Retry-After: 86400` makes the caller wait a day |
| **C. Waited for up to 10 s; when the server asks for longer, the client does not try again and gives that answer back at once** | polite, and a call never hangs for long | one number more to remember |

**How a request asks for it:**

| Option | Pros | Cons |
|---|---|---|
| **A. Two steps: `.retry(3)` and `.retry_statuses([500, 502, 504])`** | the shortest | `.retry_statuses(…)` without `.retry(3)` compiles and quietly does nothing |
| **B. One step with a value: `.retry(Retry::times(3))` or `.retry(Retry::times(3).also_statuses([500, 502, 504]))`** | the statuses cannot be given without a number of tries | a little longer |

## Decision

**C; B; C; B** (decided by the maintainer on 2026-11-29: "ok, then C"; "B"; "ok"; "B").

```rust
client
    .post_form("https://hooks.kowalski.pl/new-lead")
    .form([("lead", "Anna, anna@kowalski.pl")])
    .retry(Retry::times(3).also_statuses([500, 502, 504])) // at most 4 tries in all
    .call()
    .await
```

- **`Retry::times(3)` is at most 3 tries more,** 4 in all; after the last one the caller gets what it gave: the answer, e.g. a `503`, or the error, and an answer of a status named with `error_statuses` makes its error as without tries.
- **"Could not connect" is an error of `reqwest` while connecting,** before anything is sent: no answer of DNS, the connection refused, the greeting of TLS failed, and connecting that ran out of its own limit of time. A name refused for pointing inside a network ([ADR-0007](0007-no-address-inside-a-network.md)) is not tried again, as it would be refused again.
- **The pause before the try more of number _n_** is at random between half of `0.5 s × 2ⁿ⁻¹` and that, and never more than 10 s: 0.25–0.5 s, 0.5–1 s, 1–2 s, 2–4 s, 4–8 s, then 5–10 s. The randomness is the hasher of the standard library, whose keys are drawn at random, so it needs no crate; it spreads pauses and serves nothing secret.
- **A `Retry-After` in seconds of up to 10 is waited for,** or the client's own pause when that is longer, so `Retry-After: 0` does not bring the client back at once. One of more than 10 seconds, a date, or a value that is not a number gives that answer back at once, not tried again.
- **An answer tried again is dropped unread,** which closes its connection; its body is not read, so its size does not count.
- **Each try has the limits of time of the client** ([ADR-0003](0003-limits-of-time.md)), and the pauses come on top of them.

## Why

- **Only what the server surely did not do, unless named:** a request done twice is worse than one not done, and the caller is the one who knows whether the other end bears it.
- **Doubling and spread:** the usual way; with two or three tries the whole wait fits in a few seconds.
- **Up to 10 s:** a longer wait belongs in a queue of tasks of the application, e.g. "try again in an hour", not in a call that hangs.
- **One step with a value:** a step that quietly does nothing is a trap.
- **Checked by tests:** without a retry a `503` is given back at once; `503`, then `429`, then `200` gives the `200` after three requests; a connection hung up on before TLS is tried again, and the second one is received; connecting that runs out of its limit is tried again, with two connections; a `500` is not tried again, and is with `also_statuses([500, 502, 504])`; after the last try a `503` is given back, and with `error_statuses(500..=599)` makes the error of its status; a request that ran out of time, and a connection broken after sending, are not tried again; a name pointing inside is refused before even the first pause; a `Retry-After: 1` is waited for, and one of `11` gives the `503` back at once, with one request; the pauses, two hundred of each number, fall within their ranges and spread over more than half of them, up to the try more of number `u32::MAX`; `Retry-After` of `3` and ` 10 ` is waited for, of `11`, a date, an empty value and `-1` is not, and of `0` gives the own pause.

## Consequences

- **A call with tries can take the limit of time of the client times the number of tries, and the pauses on top.**
- **A server that asks for longer than 10 s is to be tried again by the application,** later.
