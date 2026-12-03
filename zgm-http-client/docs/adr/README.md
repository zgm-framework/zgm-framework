# Architecture decision records of `zgm-http-client`

Every choice of a concrete solution in this crate has a record here: the context, the options considered with their pros and cons, the decision, and why. A record describes the decision in force today; when a decision changes, its record is rewritten, so there is no trail of superseded records to read through.

A few things that help when reading them:

- **"The maintainer"** is the author of the crate, who makes the decisions.
- **`zgm-integrations`** is a module of this repository still being built, which connects the people of a company to services such as Google Drive through OAuth; it sends its requests through a trait the application gives it, and knows nothing of this crate.
- **Anna of the company Kowalski** stands for a person who connects an account; **the application**, e.g. leads.run, is what uses the crate.

| No. | Decision | Status | Date |
|---|---|---|---|
| [0001](0001-a-client-of-its-own-over-reqwest.md) | A crate of its own, a client over `reqwest` whose protections are always on; not written from scratch, and not known to the modules that send requests | accepted | 2026-11-29 |
| [0002](0002-post-form-and-its-answer.md) | `post_form` sends a form and gives back every answer, whatever its status, unless the caller named the status an error; the answer is then in the error | accepted | 2026-11-29 |
| [0003](0003-limits-of-time.md) | Connecting may take 5 seconds and a whole request 30, unless the builder is given other limits; a limit cannot be removed | accepted | 2026-11-29 |
| [0004](0004-the-authorities-of-the-system.md) | The certificate of a server is checked against the list of authorities of the system only; no authority can be added or left out | accepted | 2026-11-29 |
| [0005](0005-the-protections-always-on.md) | HTTPS only, no redirect followed, no proxy of the system, errors without the address, a request sent once | accepted | 2026-11-29 |
| [0006](0006-a-limit-of-the-size-of-an-answer.md) | An answer is read up to 1 MiB unless the builder is given another limit; a longer one is the error `TooBig`, with nothing of its body | accepted | 2026-11-29 |
| [0007](0007-no-address-inside-a-network.md) | No request goes to an address inside a network, written as such or pointed to by its name; a name that points inside even once is refused whole, and no address inside can be allowed | accepted | 2026-11-29 |
| [0008](0008-sending-again.md) | A request asks for tries more with `.retry(Retry::times(n))`, and is sent again only when the server surely did not do it, or on the statuses it names, after pauses that double and are spread at random, and after a `Retry-After` of up to 10 seconds | accepted | 2026-11-29 |
| [0009](0009-get.md) | `get` sends a request with its fields in the address, given with `.query(…)` and encoded by the client, and is tried again as a `post_form` is | accepted | 2026-11-29 |
