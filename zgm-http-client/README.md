# zgm-http-client

An HTTP client over [`reqwest`](https://crates.io/crates/reqwest) with its protections always on, for requests that carry secrets: a `code` and a `client_secret` sent to Google, a token exchanged at Instagram, a lead sent to the webhook of a company.

Every protection is a setting `reqwest` has, or a check around it, chosen once and fixed; none of them can be turned off.

Part of [zgm-framework](../README.md), a collection of modules used by [leads.run](https://leads.run).

> **Status:** version 0.1.0, not released yet. The API may still change before 1.0. Every design choice is written down in [docs/adr](docs/adr/README.md).

- **HTTPS only,** with the certificate of the server checked against the list of authorities of the system.
- **No redirect is followed:** a `302` is an answer like any other, so a form with a `client_secret` is never sent on to another address.
- **No address inside a network,** e.g. `127.0.0.1`, `10.0.0.5` or `169.254.169.254`, where a server in a cloud keeps its keys: neither written in the request nor pointed to by its name, checked after DNS.
- **Limits of time and of the size of an answer:** 5 s to connect, 30 s for a request, 1 MiB of an answer, unless the builder is given others; they can be changed, not removed.
- **No proxy of the system,** and **errors without the address,** which may hold a secret.
- **Every answer is an answer,** whatever its status, so the body of a `400` of Google can be read; the statuses a caller names become an error, with the answer in it.
- **Sent again only when the server surely did not do it,** and only when a request asks for it, after pauses that double and are spread at random.

## Contents

- [Install](#install)
- [Quick start](#quick-start)
- [Guide](#guide)
  - [Making a client](#making-a-client)
  - [Sending a request](#sending-a-request)
  - [Trying again](#trying-again)
  - [Errors](#errors)
- [How it works](#how-it-works)
- [How it was tested](#how-it-was-tested)
- [Running the example and the tests](#running-the-example-and-the-tests)
- [Not there yet](#not-there-yet)

## Install

Requirements: `tokio`, Rust 1.94. On Linux, the package `ca-certificates`, as the list of authorities is the system's; in an image of Docker without it, making the client fails with `HttpClientError::Setup`, when the program starts.

```toml
[dependencies]
zgm-http-client = { git = "https://github.com/zgm-framework/zgm-framework" }
```

## Quick start

Everything below is taken from the example in [`examples/tour`](examples/tour), which runs every feature of the crate from start to end.

**1. Make the client once, when the program starts, and clone it where it is needed.**

```rust
use zgm_http_client::{HttpClient, HttpClientError, Retry};

let client = HttpClient::builder().build()?;
```

**2. Send a form, e.g. a `code` for Google to exchange for tokens.**

```rust
let answer = client
    .post_form("https://oauth2.googleapis.com/token")
    .form([("code", "4/0Ab…"), ("grant_type", "authorization_code")])
    .call()
    .await?;
// 200 and {"access_token":"ya29…",…}, or 400 and {"error":"invalid_grant"}
println!("{}: {}", answer.status(), String::from_utf8_lossy(answer.body()));
```

**3. Send a `GET` with its fields in the address, e.g. Instagram's exchange of a token for one of 60 days.**

```rust
let answer = client
    .get("https://graph.instagram.com/access_token")
    .query([("grant_type", "ig_exchange_token"), ("client_secret", "…"), ("access_token", "…")])
    .call()
    .await?;
```

**4. Name the statuses that are an error, and ask for tries more.**

```rust
let answer = client
    .post_form("https://hooks.kowalski.pl/new-lead")
    .form([("lead", "Anna, anna@kowalski.pl")])
    .error_statuses(400..=599)
    .retry(Retry::times(3).also_statuses([500, 502, 504]))
    .call()
    .await;
```

## Guide

### Making a client

| Step of `HttpClient::builder()` | What it sets | Unless given |
|---|---|---|
| `connect_timeout(Duration)` | how long connecting may take, the greeting of TLS included | 5 s |
| `timeout(Duration)` | how long a whole request may take, from connecting to the last byte of the answer | 30 s |
| `max_answer_size(u64)` | how many bytes of the body of an answer the client reads | 1 MiB |

`build()` gives `Result<HttpClient, HttpClientError>`. A limit takes a number, not "none", so there is always one. The client is `Clone`, and the clones share their connections; a request that needs other limits, e.g. a big file sent to Drive, goes through a client made with them.

### Sending a request

| Function | What it sends |
|---|---|
| `post_form(address).form(fields)` | a `POST` with the fields as `application/x-www-form-urlencoded`, in their order; a request without a form does not compile |
| `get(address).query(fields)` | a `GET` with the fields encoded in the address, after those it has; `.query` is optional |

Both take, before `.call().await`:

- **`.error_statuses(statuses)`,** e.g. `400..=599` or `[500, 502, 503]`: those statuses give `HttpClientError::Status(answer)` instead of the answer. None unless given.
- **`.retry(Retry::times(n))`,** see [Trying again](#trying-again).

A `Response` has `status()`, `body()` and `into_body()`. Its `Debug` shows the status and the length of the body, not the body, as it may hold a token.

- **A redirect is an answer,** e.g. `307` with its `Location`; the client sends nothing there.
- **An address that is not of HTTPS, or is inside a network, is refused before anything is sent,** and so is a name whose DNS gives an address inside a network, even among others. No address inside can be allowed, also not for a service of the application's own network.
- **The fields are encoded by the client:** a token `IGQ+a b&x=y` goes as `IGQ%2Ba+b%26x%3Dy`.
- **With `zgm-integrations`,** whose requests go through a trait `Http` the application implements with `post_form` and `get`: the bridge to this client is in the documentation of that trait, three lines for each function. It sends no request again, as a code of OAuth works once, and gives back every answer, as `zgm-integrations` reads refusals itself.

### Trying again

```rust
.retry(Retry::times(3))                                     // at most 4 tries in all
.retry(Retry::times(3).also_statuses([500, 502, 504]))      // and on these statuses too
```

| What happened | Tried again |
|---|---|
| The client could not connect: no answer of DNS, the connection refused, the greeting of TLS failed, connecting ran out of its time | yes, nothing reached the server |
| `429` or `503` | yes, the server says it did not take it |
| A status of `also_statuses`, e.g. `500` for a webhook that bears a lead twice | yes |
| Another status, e.g. `400` or `500` | no |
| The whole request ran out of time, or the connection broke after it was sent | no, the server may have done it |
| A name pointing inside a network | no, it would be refused again |

- **A `GET` is tried again as a `POST` is,** as some APIs change things with it, e.g. Instagram's exchange of a token.
- **The pauses** are at random within 0.25–0.5 s, then 0.5–1 s, then 1–2 s, each range twice the one before, and never more than 10 s, so ten copies of a program do not come back at once.
- **A `Retry-After` in seconds of up to 10 is waited for,** or the client's own pause when that is longer. One of more than 10 seconds, or a date, gives that answer back at once: a long wait belongs in a queue of tasks of the application.
- **After the last try the caller gets what it gave:** the answer, e.g. a `503`, or the error. Each try has the limits of time of the client, and the pauses come on top of them.

### Errors

| `HttpClientError` | When | Sent? |
|---|---|---|
| `NotAnAddress` | the text is not an address | no |
| `NotHttps` | the address is not of HTTPS | no |
| `InsideAddress` | the address, or one its name points to, is inside a network | no |
| `TimedOut` | connecting, or the whole request, ran out of its time | maybe |
| `Failed(reqwest::Error)` | no answer for another reason: nothing listens, the certificate is not trusted, the connection broke | maybe |
| `TooBig { status, limit }` | the answer is longer than the client reads; nothing of its body is kept | yes |
| `Status(Response)` | the answer has a status named with `error_statuses`; the answer is in it | yes |
| `Setup(reqwest::Error)` | the client could not be made, e.g. the list of authorities of the system could not be read | no |

No error says the address of its request, nor the body of an answer.

## How it works

**The client** is a `reqwest::Client` built once with `https_only`, no redirects, `no_proxy`, the two limits of time, and `rustls` checking certificates through `rustls-platform-verifier`, against the list of the system. `reqwest` is compiled without its default features, so neither the proxy of the system nor the unpacking of answers is in it; the client asks for no packed answer, and counts the very bytes that come.

**The checks of an address** come before anything is sent: it is parsed, which writes every spelling of an address the usual way, e.g. `https://2130706433/` as `127.0.0.1`; then it must be of HTTPS, and an address written in it must not be inside a network. A name goes through a resolver of the crate's own: the resolver of the system, as `reqwest` has by default, whose addresses are all checked, and the client connects only to the ones it gave back, so nothing can point elsewhere between the check and the connection. An IPv6 address is of the internet only in `2000::/3`, outside its blocks of protocols and documentation; an IPv4 carried in one, e.g. `::ffff:127.0.0.1`, is judged by itself.

**An answer** is read piece by piece up to the limit; one that says beforehand, in its `Content-Length`, that it is longer is refused unread, and its connection closed. An answer to be tried again is dropped unread.

**The pauses** are random from the hasher of the standard library, whose keys are drawn at random, so the crate needs no crate of randomness; they spread pauses, and serve nothing secret.

## How it was tested

There are 42 tests in [`src/tests`](src/tests), against servers of HTTPS on `127.0.0.1` written for the tests, with a certificate of a test authority made anew in every test by `rcgen`. A function only these tests see makes a client that trusts that authority and reaches `127.0.0.1`; the tests of the other protections use the client of the builder, which does neither. The servers answer as a test asks: a whole answer, an answer in pieces, one that says it is 10 GiB long and sends nothing, a redirect, a connection closed before TLS or after the request, no answer at all, a different answer to every connection; and they keep what they received, so a test sees what was sent, and that nothing was.

Among them: the lines of the requests as they arrive, a token with `+`, `&` and `=` encoded; a certificate of an authority the system does not know refused with `UnknownIssuer`; a redirect not followed; both limits of time, the one of connecting before the greeting of TLS; answers of exactly the limit and of a byte more, with a length and in pieces; the client hanging up on an answer that is too long; the first and last addresses of every block inside a network and those next to their edges, `127.0.0.1` in five spellings and `localhost`, with no connection made; every case of the table of trying again, the pauses within their ranges and spread over them, and `Retry-After`; no error saying a secret from the address; and the proxy of the system not used, with its variables pointing nowhere, in a copy of the test binary, as a variable cannot be set in the process without `unsafe`, which the crate forbids.

The example runs against Google and Instagram, over the internet.

## Running the example and the tests

Commands are in the [`justfile`](justfile). The tests need no database and no internet; the example needs the internet.

```bash
just          # runs the tour: cargo run --example tour
just test     # the tests
just build    # only compiles
```

The tour sends Google a made-up `code` and prints its refusal, `401` and `invalid_client`, first as an answer and then as an error of its status; sends Instagram a made-up token in the fields of a `GET` and prints its `400`; tries Google again with tries more, and shows its refusal is not tried again; and shows what the client refuses before anything is sent: an address of HTTP, `169.254.169.254`, `localhost`, `127.0.0.1` as one number, a private network, and a text that is not an address.

## Not there yet

- **Sending a body of JSON,** or of other kinds than a form, and methods other than `POST` and `GET`.
- **Headers given by the caller,** e.g. `Authorization: Bearer …` for an API of Google.
- **Reading the headers of an answer,** other than `Retry-After`, which the client reads itself.
- **Fetching a file in pieces,** without holding it whole in memory.

## Decisions

Every choice in this crate has a record in [docs/adr](docs/adr/README.md): the context, the options considered with their costs, the decision and why. The records describe the decisions in force today.

## Security

Please report vulnerabilities privately; see [SECURITY.md](../SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.
