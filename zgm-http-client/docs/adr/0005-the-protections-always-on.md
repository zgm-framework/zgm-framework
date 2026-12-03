# ADR-0005: HTTPS only, no redirect followed, no proxy of the system, errors without the address, a request sent once

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`Cargo.toml`, `src/client.rs`, `src/error.rs`, `src/tests/post_form.rs`)

## Context

- **What `reqwest` does unless told otherwise:** it sends to `http://` addresses, follows up to ten redirects (and a `307` sends the form again, to the new address), uses a proxy named by a variable such as `HTTPS_PROXY` or by the settings of the system, and says the address in the text of its errors.
- **A request of OAuth carries secrets:** the `client_secret` in the form at Google, or in the address at Instagram, e.g. `…/access_token?client_secret=…&access_token=…`.
- **`zgm-integrations` decides itself whether to try again,** and Google's `code` works once.

## Options considered

The maintainer was shown the scope of the crate (eight protections, with these among them) and asked whether to add or take out anything; there was no other option per protection.

## Decision

**All of them, always on** (decided by the maintainer on 2026-11-29: shown the scope, answered by asking for a convenient API of retrying from the start, which [ADR-0001](0001-a-client-of-its-own-over-reqwest.md) records).

- **HTTPS only:** `post_form` and `get` refuse an address that is not one of HTTPS with `NotHttps`, before connecting; `reqwest`'s own `https_only` is a second guard.
- **No redirect followed:** a `3xx` is an answer ([ADR-0002](0002-post-form-and-its-answer.md)), and nothing is sent to its `Location`.
- **No proxy of the system:** `reqwest` is built without its feature `system-proxy`, and the client with `no_proxy`, so neither the variables nor the settings of the system send a request through another server.
- **Errors without the address:** an error of `reqwest` is kept without its address (`without_url`), and the crate's own errors say none; `NotAnAddress` does not repeat the text it was given.
- **A request sent once:** the client does not try again unless a request asks for it, also when a server closes the connection without an answer; and a request that asks for it is sent again only when the server surely did not do it, or on the statuses it names ([ADR-0008](0008-sending-again.md)).

## Why

- **Each of them closes a way for a secret to leave:** to another address, through another server, into a log.
- **Checked by tests:** an address of `http://` is refused and the listener there gets no connection; a `307` to another server is the answer and that server receives nothing; with every variable of a proxy pointing at a port where nothing listens, a request still reaches its server (in a copy of the test binary, as a variable cannot be set in the process without `unsafe`, which the crate forbids); no error, its sources included, says a secret from the address, whether the certificate was refused, the address was of `http://`, or it was not an address; a server that closes without an answer receives the request once.

## Consequences

- **A request that should go through a proxy, e.g. in a network of a company, cannot be sent with this client.**
- **An error does not tell which address failed;** the caller knows which one it sent.
