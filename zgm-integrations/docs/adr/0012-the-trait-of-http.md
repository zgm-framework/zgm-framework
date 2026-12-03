# ADR-0012: The module sends no request itself: the application gives the builder a trait `Http` with `post_form` and `get`, which gives back every answer, and the module keeps a limit of time of its own

> **Status:** accepted
> **Date:** 2026-12-02
> **Applies to:** `zgm-integrations` (`src/http.rs`, `Http`, `HttpAnswer`, `HttpError`, `IntegrationsError::{Http, TimedOut}`, `Integrations::builder`, `src/exchange.rs`, `tests/common/mod.rs`)

## Context

- **`finish` exchanges a code for tokens at the provider, over the internet** ([ADR-0013](0013-finish.md)): for Google one `POST` of a form to `https://oauth2.googleapis.com/token`; for Instagram a `POST` of a form, then a `GET` that exchanges the token of an hour for one of 60 days ([ADR-0006](0006-what-the-module-knows-of-a-provider.md)).
- **The request carries the client secret of the integration,** so it must not be sent on to another address, e.g. after a redirect.
- **The module depends on no other module of the application's** ([ADR-0001](0001-credentials-kept-by-another-module.md)), and reaches the module of credentials through a trait given once to the builder ([ADR-0009](0009-the-trait-of-secrets.md)).
- **`zgm-http-client`, a crate of this repository, was written for such requests** (on 2026-11-29, at the maintainer's request): HTTPS only, no redirect followed, limits of time and of the size of an answer, no address inside a network, every answer given back whatever its status.
- **The tests of the module run with no internet,** and must see what the module sends.

## Options considered

**Who sends the requests:**

| Option | Pros | Cons |
|---|---|---|
| **A. The module, with `reqwest`** | nothing for the application to write | brings the application a library of HTTP and of TLS of the module's choosing; the tests would need the fixed address of Google replaced |
| **B. The application, through a trait given once to the builder, as `Secrets`: "send this request and give back the answer"** | the module builds the request and reads the answer, and the tests put a provider in memory in place of the internet | the application writes a bridge, a few lines to its HTTP client |

**What the trait offers:**

| Option | Pros | Cons |
|---|---|---|
| **A. What the module sends, as `zgm-http-client` offers it: `post_form(address, form)` now, and `get` when a function needs it** | the bridge is one call for each function, with nothing to tell apart | a new kind of request is a new function of the trait |
| **B. One general function, `send(request)`, with a method, an address and a body** | covers every request at once | the bridge tells the methods apart, and the module encodes the form itself |

## Decision

**Who: B. What: A** (decided by the maintainer on 2026-11-29, who: "well then B, only first a good HTTP client would have to be written separately, with all the protections, right?", "well, but exactly a client over reqwest", which became `zgm-http-client`; on 2026-12-02, what: "well then A", after asking "wait, remind me what this is about", answered with the timeline of Anna at 12:00 and 12:01). `get` joined the trait at once, with Instagram's exchange for 60 days in `finish` ([ADR-0013](0013-finish.md)).

```rust
#[async_trait]
pub trait Http: Send + Sync + 'static {
    async fn post_form(&self, address: &str, form: &[(&str, &str)]) -> Result<HttpAnswer, HttpError>;
    async fn get(&self, address: &str, query: &[(&str, &str)]) -> Result<HttpAnswer, HttpError>;
}

pub struct HttpAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

let integrations = Integrations::builder()
    .pool(pool)
    .secrets(AppSecrets(credentials))
    .http(AppHttp(http_client))         // the application's bridge, e.g. to zgm-http-client
    .run_jobs_in_background(|error: JobError| eprintln!("{}: {}", error.job, error.error))
    .build();
```

- **`.http(…)` is a required builder step,** as `secrets` and the loop are.
- **Every answer is given back, whatever its status,** e.g. Google's `400` with `invalid_grant`: the module reads it itself. An error of the bridge is that no answer came, and comes to the caller as `IntegrationsError::Http`, wrapping the bridge's own, as `SecretsError` does.
- **The trait's documentation says what a bridge keeps:** no redirect followed, and a request sent again only when it surely did not reach the provider, e.g. the connection was refused, as a code works once. `zgm-http-client` keeps both by itself; its bridge is in the documentation of the trait.
- **The module waits 30 seconds at most for each answer,** whatever the limits of the bridge, and gives `IntegrationsError::TimedOut` after them; it sends no request again.
- **`HttpAnswer` does not print its body in `Debug`,** only its status and length, as it may hold a token.

## Why

- **The application chooses its HTTP client,** and the module does not bring one of its own, as with the module of credentials.
- **A function for each kind of request:** the bridge stays a call for each, and the module, which knows the providers, builds the form.
- **A limit of time of the module's own:** a bridge without one cannot leave `finish`, and Anna's browser, waiting for ever. 30 seconds is the limit of a request of `zgm-http-client`.
- **Checked by tests,** with providers answering from memory, which remember every request: Google gets one `POST` to its address of tokens, with the fields of the exchange and the PKCE verifier; Instagram a `POST` without a verifier, then a `GET` with `ig_exchange_token`; a provider that cannot be reached is `IntegrationsError::Http`, and the request is sent once. A unit test, with the clock of the test paused, sees a provider that never answers give `IntegrationsError::TimedOut` after exactly 30 seconds. Tests in the documentation check that the module does not build without `http`. The bridge to `zgm-http-client` in the documentation of the trait was compiled against that crate in a crate made for the check and not kept (on 2026-12-02).

## Consequences

- **The application writes a bridge,** three lines for each function with `zgm-http-client`, as the documentation of the trait shows.
- **Instagram's `finish` may wait up to a minute,** 30 seconds for each of its two requests.
- **A new kind of request is a new function of the trait only if neither `post_form` nor `get` does it;** the refresh of a token needed none, as Google's is a `post_form` and Instagram's a `get` ([ADR-0014](0014-access-token.md)).
