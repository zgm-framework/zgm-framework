# ADR-0006: An answer is read up to 1 MiB unless the builder is given another limit; a longer one is the error `TooBig`, with nothing of its body

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/client.rs`, `src/error.rs`, `src/tests/answer_size.rs`)

## Context

- **`reqwest` reads a whole body into memory when asked for it,** however long it is: a broken or a hostile server can send 10 GiB and the application holds them all.
- **The answers differ in size:** Google answers the exchange of a `code` with some 500 bytes; a file fetched from Drive may have 50 MB.
- **A packed answer can grow when unpacked,** e.g. a few kilobytes of gzip into gigabytes. The client is built without the features of `reqwest` that unpack (`gzip`, `brotli`, `deflate`, `zstd`), so it asks for no packed answer and unpacks none.
- **The limits of time are given to the builder, with defaults** ([ADR-0003](0003-limits-of-time.md)).

## Options considered

**How the limit is set:**

| Option | Pros | Cons |
|---|---|---|
| **A. Fixed in the crate: 1 MiB** | nothing to set | a file of 50 MB fetched from Drive through the client fails |
| **B. 1 MiB unless the builder is given another limit** | the client also fits fetching files | one setting more |

**What the caller gets when an answer is longer:**

| Option | Pros | Cons |
|---|---|---|
| **A. The error `TooBig { status, limit }`, with nothing of the body** | simple; nothing of half an answer goes further | what the server began to write is not seen |
| **B. An error with the first 1 MiB of the body** | one can look at what it was | half a JSON cannot be read anyway, and it may hold a token that then ends up in a log |

## Decision

**B, and A** (decided by the maintainer on 2026-11-29: "ok, then B"; "A").

```rust
let client = HttpClient::builder()
    .max_answer_size(100 * 1024 * 1024) // 1 MiB unless given
    .build()?;
// A longer answer:
// Err(HttpClientError::TooBig { status: 200, limit: 104_857_600 })
```

- **The limit is a number of bytes, not an `Option`,** so there is always one.
- **An answer that says beforehand, in its `Content-Length`, that it is longer is refused without reading;** one with no length is read piece by piece and refused once the pieces add up to more. An answer of exactly the limit is read whole.
- **The connection of a refused answer is closed:** the answer is dropped unread, and is not given back to the pool.
- **`TooBig` comes before an error of a status:** an answer of `500` longer than the limit is `TooBig { status: 500, … }`, as there is no whole answer to put in `Status`.

## Why

- **The limit as the limits of time:** defaults that fit an exchange of OAuth, and a way out for files.
- **Nothing of the body:** a part of an answer helps nobody, and may hold a secret.
- **Checked by tests:** an answer that says 10 GiB are coming and sends nothing of them is refused at once, not at the limit of time, and the server sees the client hang up; one that comes out 1001 bytes long in pieces, with a limit of 1000 and the connection kept open, is refused, its error says nothing of its body, and the server sees the client hang up; answers of exactly 1000 bytes, with a length and in pieces, are read whole; with the defaults, 1 MiB is read and a byte more is refused; an answer of `500` too long with `error_statuses(400..=599)` is `TooBig`; the request asks for no packed answer, with no `Accept-Encoding`.

## Consequences

- **Fetching a file bigger than the limit takes a client made with a bigger one,** as with the limits of time.
- **The whole body is still held in memory, up to the limit;** a file of gigabytes is not for this client.
