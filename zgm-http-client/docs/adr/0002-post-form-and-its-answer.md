# ADR-0002: `post_form` sends a form and gives back every answer, whatever its status, unless the caller named the status an error; the answer is then in the error

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/client.rs`, `src/response.rs`, `src/error.rs`, `src/tests/post_form.rs`)

## Context

- **Google answers a `code` it refuses with `400` and a body that says why,** e.g. `{"error":"invalid_grant"}` when Anna's `code` has expired or was used already; `zgm-integrations` has to read it, to tell "Anna, click again" from a failure.
- **A redirect is an answer with a status of `3xx`,** and the client does not follow it ([ADR-0005](0005-the-protections-always-on.md)).
- **The body of an answer may hold a token,** e.g. `{"access_token":"ya29…"}`, and what is printed with `{:?}` tends to end up in a log.

## Options considered

**What an answer with a status of `4xx` or `5xx` is:**

| Option | Pros | Cons |
|---|---|---|
| **A. An answer, with its status in it; an error only when no answer came: a limit of time, no connection, a certificate refused** | `zgm-integrations` reads the body of a `400` | the caller checks the status itself |
| **B. An error** | shorter when only a `200` matters | the body Google wrote has to be dug out of the error |

## Decision

**A, with a step that names the statuses that are an error** (decided by the maintainer on 2026-11-29: shown A as recommended, "maybe let there be another method where one says which statuses are an error"; shown the step, "ok").

```rust
let answer = client
    .post_form("https://oauth2.googleapis.com/token")
    .form([("code", "4/0Ab…"), ("grant_type", "authorization_code")])
    .error_statuses(400..=599) // or some: [500, 502, 503]; none unless given
    .call()
    .await;
// Err(HttpClientError::Status(answer)) with answer.status() == 400
// and answer.body() == {"error":"invalid_grant"}
```

- **The form is sent as `application/x-www-form-urlencoded`,** its fields in their order; a request without a form does not compile.
- **`Response` holds the status and the whole body;** its `Debug` shows the status and the length of the body, not the body.
- **`HttpClientError::Status` holds the `Response`,** so what the server wrote is not lost; its text says the status only.
- **The other errors:** `NotAnAddress`, `NotHttps` and `InsideAddress` (nothing is sent, [ADR-0007](0007-no-address-inside-a-network.md)), `TimedOut`, `Failed` (no answer for another reason), `TooBig` (the answer is longer than the client reads, [ADR-0006](0006-a-limit-of-the-size-of-an-answer.md)), `Setup` (the client could not be made).

## Why

- **Every answer is an answer:** in OAuth the body of a `400` says what went wrong.
- **The step:** a caller to whom any status but `200` is a failure says so once, and still has the body.

## Consequences

- **A `302` is an answer like a `200`;** a caller that only looks at `body()` without the status reads the body of a redirect.
