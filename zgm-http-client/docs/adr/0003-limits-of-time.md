# ADR-0003: Connecting may take 5 seconds and a whole request 30, unless the builder is given other limits; a limit cannot be removed

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/client.rs`, `src/tests/post_form.rs`)

## Context

- **A server that does not answer would hold Anna, and a task of the application, for ever:** `reqwest` has no limit of time unless it is given one.
- **Requests differ in how long they need:** Google exchanges a `code` in well under a second; sending a big file to Drive may take minutes.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| **A. Fixed in the crate: 5 s to connect, 30 s for the whole request** | nothing to set | a big file sent to Drive through the client does not fit in 30 s |
| **B. 5 s and 30 s unless the builder is given other limits** | the client also fits longer requests | one setting more |

## Decision

**B** (decided by the maintainer on 2026-11-29: "B").

```rust
let client = HttpClient::builder().build()?; // 5 s and 30 s
let patient = HttpClient::builder()
    .timeout(Duration::from_mins(5))
    .build()?;
```

- **`connect_timeout`** limits connecting, the greeting of TLS included; **`timeout`** the whole request, from connecting to the last byte of the answer.
- **A limit takes a `Duration`, not an `Option`,** so there is always one.
- **When a limit runs out, the error is `TimedOut`;** the server may have received the request, so it says nothing of whether the request was done.

## Why

- **Defaults that fit an exchange of OAuth,** and a way out for the requests that need more.
- **Checked by tests:** a server that receives the request and never answers ends it at the limit of the whole request, and has the request; a listener that accepts the connection and never answers the greeting of TLS ends it at the limit of connecting, long before the other one.

## Consequences

- **The limits are those of a client, not of a request:** a request that needs more is sent through a client made with more.
