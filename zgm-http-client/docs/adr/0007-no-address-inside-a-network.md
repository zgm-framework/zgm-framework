# ADR-0007: No request goes to an address inside a network, written as such or pointed to by its name; a name that points inside even once is refused whole, and no address inside can be allowed

> **Status:** accepted
> **Date:** 2026-11-29
> **Applies to:** `zgm-http-client` (`src/inside.rs`, `src/client.rs`, `src/error.rs`, `src/tests/inside.rs`)

## Context

- **An address may come from a user,** e.g. the company Kowalski gives leads.run its webhook, `https://hooks.kowalski.pl/new-lead`. Someone hostile gives instead `https://169.254.169.254/latest/meta-data/…`: on a server in a cloud, e.g. of AWS, the keys of the server lie there, and the client would fetch them itself. This is called SSRF.
- **A name can point inside too,** e.g. `https://metadata.hostile.example` whose DNS gives `169.254.169.254`, and can point elsewhere a moment later.
- **An address written as such, e.g. `https://127.0.0.1/`, reaches no resolver of names in `reqwest`;** and it has many spellings, e.g. `https://2130706433/` or `https://0x7f.1/` for `127.0.0.1`.
- **For the constant addresses of Google the check is a reserve;** it matters for the addresses users give.

## Options considered

**Which addresses are inside** (one proposal, accepted): anything but the internet.

| What | E.g. |
|---|---|
| This server | `127.0.0.1`, `::1`, `localhost` |
| A private network | `10.…`, `172.16–31.…`, `192.168.…`, `fc00::/7` |
| A link, with the keys of a server in a cloud | `169.254.…`, `fe80::/10` |
| The networks of operators, e.g. Tailscale | `100.64–127.…` |
| Special: "nothing", broadcast, multicast, reserved, documentation | `0.…`, `255.255.255.255`, `224.…`, `192.0.2.…` |
| IPv6 that carries an IPv4, judged by that IPv4 | `::ffff:127.0.0.1` |

**A name that points both outside and inside,** e.g. `93.184.216.34` and `10.0.0.5`:

| Option | Pros | Cons |
|---|---|---|
| **A. The whole name is refused** | simple and loud; a name pointing inside is suspicious | a service with a wrong DNS does not work at all |
| **B. The addresses inside are dropped, the client connects to the others** | such a service works | quietly: nobody learns the name pointed inside |

Both are safe: in neither does the client connect to `10.0.0.5`.

**Whether the application can call a service in its own network,** e.g. `https://10.0.0.5`:

| Option | Pros | Cons |
|---|---|---|
| **A. No, never** | the protection cannot be turned off or weakened | such a service needs another client |
| **B. A step of the builder with the addresses allowed, e.g. `.allow_inside(["10.0.0.5"])`** | a known service inside works, the rest is still refused | an entry of `10.0.0.0/8` opens all the network of the company to a webhook |
| **C. A step that turns the check off** | simple | a switch, which the client has nowhere else |

## Decision

**The list; A; A** (decided by the maintainer on 2026-11-29: "ok"; "well then A"; "well then A").

- **An address written in the request** is checked in `post_form`, after the address is parsed, so every spelling is checked in its usual one.
- **A name** is resolved by the system, as `reqwest` does by default, through a resolver of the crate's own (`OutsideOnly`), which refuses it when one of its addresses is inside; the client connects only to the addresses that resolver gave back, so nothing can point elsewhere between the check and the connection.
- **IPv6** is of the internet only in its global block, `2000::/3`, and there not in the blocks of protocols (`2001::/23`, e.g. Teredo) and of documentation (`2001:db8::/32`, `3fff::/20`). An IPv4 carried as `::ffff:a.b.c.d`, by NAT64 as `64:ff9b::a.b.c.d`, or by 6to4 as `2002:aabb:ccdd::` is judged by itself.
- **The error is `InsideAddress`;** nothing is sent, and it says neither the address nor the name.
- **The tests of this crate reach their servers on 127.0.0.1** through the functions only they see (`HttpClient::trusting` and `HttpClient::of_the_system_reaching_inside`, under `#[cfg(test)]`).

## Why

- **Anything but the internet:** a list of what is allowed could not be kept, and what is not the internet holds no service of someone else.
- **The name refused whole, and nothing allowed:** nothing happens quietly, and there is nothing for an application to get wrong; as with the authorities of certificates, the protection is the same everywhere ([ADR-0004](0004-the-authorities-of-the-system.md)).
- **Checked by tests:** the first and the last addresses of the blocks are inside, as are the carried ones, e.g. `::ffff:169.254.169.254`, `64:ff9b::a00:5` and `2002:7f00:1::`, and AWS's `fd00:ec2::254`; the addresses next to the edges, e.g. `172.15.255.255` and `172.32.0.0`, and those of Google and Cloudflare, also carried, are not; a name with one address inside among others is refused; `127.0.0.1` written as itself, as `[::1]`, as `2130706433`, as `0x7f.1` and as `[::ffff:127.0.0.1]`, and `169.254.169.254` and `10.0.0.5`, are refused, and a listener on that port gets no connection; `localhost` is refused after the resolver of the system gives its addresses, with no connection either; the error says no secret from the address.

## Consequences

- **A service inside the network of the application, or of a company, is not reached with this client.**
- **A name of a service with one wrong record of DNS pointing inside is not reached at all.**
