# ADR-0001: A crate of its own, a client over `reqwest` whose protections are always on; not written from scratch, and not known to the modules that send requests

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (the whole crate)

## Context

- **`zgm-integrations` is about to send its first request over the network:** `finish` exchanges Anna's `code` for tokens at Google, e.g. `POST https://oauth2.googleapis.com/token` with the `client_secret` of the application in the form.
- **It sends it through a trait the application gives its builder,** "send this request and give me the answer", as it reads secrets through a trait; it builds the request and reads the answer itself (decided in `zgm-integrations` on 2026-11-29).
- **Such a request carries secrets,** so how it is sent matters: where it may go, how long it may hang, what ends up in a log.
- **The repository has no HTTP client yet.** `reqwest` is the client most of Rust uses, with TLS by `rustls`.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| **A. A crate of its own over `reqwest`, with its protections on and no way to turn them off** | every application gets the same protections; the adapter of `zgm-integrations` is a few lines | one crate more |
| **B. A client written from scratch, HTTP and TLS** | no dependency | the surest way to holes; years of work `reqwest` and `rustls` have done |
| **C. No crate: each application sets up `reqwest` itself** | nothing to build | each application has to know and remember every setting, e.g. not to follow a redirect with a `client_secret` in the form |

## Decision

**A** (decided by the maintainer on 2026-11-29: "we would first need to write separately some good HTTP client, with all the protections"; "but exactly a client over reqwest"; on a module of its own, in a worktree of its own, with `finish` waiting: "yes, I think so"; on its name: "make it a separate crate zgm-http-client").

- **What it protects, always:** HTTPS only, with the certificate checked against the list of the system ([ADR-0004](0004-the-authorities-of-the-system.md)); limits of time ([ADR-0003](0003-limits-of-time.md)); no redirect followed, no proxy of the system, errors without the address, a request sent once ([ADR-0005](0005-the-protections-always-on.md)); a limit of the size of an answer ([ADR-0006](0006-a-limit-of-the-size-of-an-answer.md)); no address inside a network ([ADR-0007](0007-no-address-inside-a-network.md)).
- **Retrying, from the start, with a convenient API,** off unless a request asks for it (the maintainer: "so that some API is convenient for retrying too, right away"); [ADR-0008](0008-sending-again.md) says when, how often and with which pauses.
- **`zgm-integrations` does not depend on it,** nor it on `zgm-integrations`: the application joins them with an adapter.
- **Two functions:** `post_form` ([ADR-0002](0002-post-form-and-its-answer.md)), as a form sent with `POST` is all `finish` needs at Google, and `get` ([ADR-0009](0009-get.md)), for Instagram's token of 60 days, which is exchanged with its secret in the address.

## Why

- **Over `reqwest`:** it already encrypts and checks certificates; what an OAuth request needs on top is a handful of its settings, chosen once and fixed.
- **A crate of its own:** the protections are then not something every application has to get right.

## Consequences

- **The crate brings `reqwest` and `rustls`, with the cryptography of `aws-lc-rs`, into the application** that uses it.
- **It has no database and no tenant:** it keeps nothing.
