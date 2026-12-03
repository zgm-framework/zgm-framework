# ADR-0004: The certificate of a server is checked against the list of authorities of the system only; no authority can be added or left out

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/client.rs`, `src/tests/server.rs`, `src/tests/post_form.rs`)

## Context

- **A server of HTTPS shows a certificate, e.g. "I am `oauth2.googleapis.com`", signed by an authority,** e.g. Google Trust Services or Let's Encrypt. The client trusts it when the authority is on its list of about 150, and its name is the one of the address.
- **Someone who answers in place of Google,** e.g. through a false Wi-Fi in a café, gets no certificate for `oauth2.googleapis.com` from an authority on the list, so the client hangs up and the `client_secret` stays secret.
- **An authority can lose the trust:** in 2011 DigiNotar was broken into, issued a false certificate for `*.google.com`, and was taken off every list.
- **`reqwest` 0.13 checks against the list of the system by default** (`rustls-platform-verifier`): on Linux the file `/etc/ssl/certs/ca-certificates.crt` of the package `ca-certificates`, on a Mac its keychain.

## Options considered

**Where the list comes from:**

| Option | Pros | Cons |
|---|---|---|
| **A. The system** | the system updates it, e.g. takes off an authority like DigiNotar, with no new build of the application; an authority of a company installed in the system works | an image of Docker without `ca-certificates` has no list, so making the client fails, loudly, when the program starts |
| **B. Mozilla's list, built into the program (`webpki-roots`)** | the same everywhere, also in an empty image of Docker | frozen when the program is built: an authority taken off stays trusted until the crate is updated and the program built again |
| **C. The system, and the built-in list when it has none** | also works in an empty image | it depends on the machine which list is used, and where the built-in one is, B's problem is back |
| **D. For an address, one authority only, e.g. only Google Trust Services for `oauth2.googleapis.com`** | the strongest: a false certificate of any other authority fails | breaks when the provider changes its authority; does not fit addresses not known beforehand, e.g. a webhook of Kowalski |

**Whether the list can be changed:**

| Option | Pros | Cons |
|---|---|---|
| **A. An authority can be added** | a service with an authority of its own works without installing it in the system | someone can add an authority they should not trust |
| **B. An authority can be left out, e.g. one the system still trusts** | the client can stop trusting it before the system does | `reqwest` cannot; the check of the system would have to be wrapped in one of the crate's own |
| **C. Neither** | the list is the system's, and that is all | none found |

## Decision

**The system's list, and neither added to nor left out of** (decided by the maintainer on 2026-11-29: after asking what trusted certificates are, whether it is about the certificate of HTTPS, whether it is the authority that issued it, and whether a false DNS in a Wi-Fi with a certificate of Let's Encrypt would pass, and being shown the four options: "ok, A"; preferring at first leaving out to adding: "better that it is the system's plus an option to add left-out ones, not the other way around", "well, 1"; shown what leaving out costs: "ah well, if it is hard, skip it, let it be the system's and that's it").

- **No setting turns the check off,** for every server or for one.
- **The tests of this crate trust their test authority through a function only they see** (`HttpClient::trusting`, under `#[cfg(test)]`), so they lie in `src/tests`, not in `tests/`.

## Why

- **The system knows the list best,** and a missing list ends in an error, not in an open door.
- **Nothing to add or leave out:** nothing for an application to get wrong; leaving out would need a check of the crate's own around the system's.
- **Checked by tests:** a client with the system's list only refuses a server whose authority the system does not know, with `UnknownIssuer`, and the server receives no request; the test authority signs a certificate valid from yesterday to tomorrow, as the system of a Mac refuses one of a server valid for longer than 825 days.

## Consequences

- **An image of Docker needs the package `ca-certificates`,** e.g. `apt-get install ca-certificates`; without it, on Linux, `HttpClient::builder().build()` gives `Setup`, as the check of the system finds no authority (`rustls-platform-verifier` 0.7.1 refuses an empty list when it is made, read on 2026-11-29). When the list was offered to the maintainer, this was said wrongly as every request failing from the first one; the decision does not change with it.
- **A service behind an authority of a company is reached only once that authority is in the system.**
