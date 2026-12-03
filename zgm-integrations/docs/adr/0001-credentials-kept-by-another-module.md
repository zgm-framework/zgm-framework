# ADR-0001: The module keeps no credentials: they lie in a module of credentials, reached through a narrow trait; a client holds the UUIDs of its three secrets, and a connection is the owner of its tokens

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (the tables of the module; the trait `Secrets`, which grows with the functions that use it)

## Context

- **An OAuth connection needs secrets:** the client secret the provider gave when the application was registered, and the tokens of each person who connected, e.g. Anna's access token to her Instagram. With them anybody can read Anna's files or posts.
- **The client id and the redirect URI are not secret,** as both go to the browser in the link to the consent screen. But a provider shows the application and its owner for a client id, and a redirect URI can hold a company's domain, so either, in the clear, can tell whose a UUID is.
- **The repository keeps a link boundary:** a copy of a module's database without the application and its keys names no company and no person.
- **`zgm-credentials` already keeps the secrets an application itself uses** to reach other systems: secrets a person enters, e.g. the password to an SMTP server, with versions, a time for a new version to reach every copy of the program and a window before deletion; and machine secrets, values from a provider, e.g. a refresh token, under the address `(tenant_id, owner_type, owner_id, name)`, overwritten by code, deleted at once, also all of one owner together (`delete_machine_secrets_of_owner`).
- **Today `zgm-credentials` reads a secret by its scope and name,** e.g. `read(&context, "smtp", "password")`. The UUID of a secret is internal: no function gives it or takes it.
- **`zgm-iam` reads the settings of tenants through a trait** given in its builder, and the application writes the bridge to `zgm-settings`; the modules do not depend on each other.

## Options considered

**Who keeps the credentials:**

| Option | Pros | Cons |
|---|---|---|
| **A. Another module, through a trait** | one module encrypts, rotates keys and deletes secrets for the whole application; this module has no key and no cipher | the application writes a bridge; a credential and its row live in two modules |
| **B. This module, encrypted with a `Cipher` the application gives, as in `zgm-iam`** | one module, one transaction | a second place for secrets next to `zgm-credentials`, with its own keys and rotation |

**What this module is given of the other:**

| Option | Pros | Cons |
|---|---|---|
| **A. A narrow trait with only what this module needs:** read the values of a client; write, read and delete the tokens of a connection | the module can do nothing else with the credentials, e.g. change the values of a client; the bridge decides how they are kept | the application writes the bridge |
| **B. The module of credentials itself, e.g. `zgm_credentials::Credentials`** | no bridge | this module depends on that one and can do everything it can |

**Which values go there:**

| Option | Pros | Cons |
|---|---|---|
| **A. The secret, the client id, the redirect URI and the tokens** | nothing of the module tells whose a UUID is | a client id cannot be read with SQL by hand |
| **B. Only the secret and the tokens; the client id and the redirect URI in the clear** | a client id is readable in the module's table | a client id and a domain can name the company |

**Who enters the values of a client:**

| Option | Pros | Cons |
|---|---|---|
| **A. A person, in the module of credentials, as any other secret; this module is told where they lie** | a new version of the client secret goes through the versions, the propagation time and the deletion window of the module of credentials; adding a client is one write in one module | the values are entered in one place and the client added in another |
| **B. This module takes the values and writes them through the trait** | one call adds a client with its values | the module passes on secrets it does not need to see; a write in two modules that can fail halfway |

**How a client points to its secrets:**

| Option | Pros | Cons |
|---|---|---|
| **A. The UUIDs of three secrets, one per value, in three columns** | a relation to a concrete secret; a new version of the client secret touches only that secret | `zgm-credentials` must first give the UUID of a secret and read by it |
| **B. The name of a scope of the tenant, e.g. `google_app`, holding the three secrets** | works with `zgm-credentials` as it is: a scope name is unique in a tenant and cannot change | a name, not a relation; the module relies on the names of the secrets inside the scope |
| **C. The id of the client's row as the owner of its secrets** | this module knows no ids of the other | only machine secrets have an owner; a person cannot enter them |
| **D. The UUID of one secret that holds the three values, e.g. as JSON** | one column | a format of the value to agree on; a new client secret rewrites the client id too |

**How a connection points to its tokens:**

| Option | Pros | Cons |
|---|---|---|
| **A. The id of the connection's row as the owner of its tokens,** e.g. `(Kowalski, oauth_connection, 9b1c…, access_token)` | the address of machine secrets in `zgm-credentials`; one call deletes all the tokens of a connection | the module of credentials takes an owner from outside |
| **B. The UUIDs of the tokens in the connection's row** | the same as a client | the tokens are rewritten on every refresh |

## Decision

**Who: A. What: A. Which values: A. Who enters: A. A client: A. A connection: A** (decided by the maintainer on 2026-11-28: "this module should rather not be responsible for storing credentials", "it should take as a trait some other module that can store and handle credentials"; "I think we should maybe not give the whole credentials to integrations", and "ok" to the list of what the module needs; on the client id "well, let it go to credentials too", on the redirect URI "let it go too"; "wait, why give client_id and client_secret to integrations, it is better to set them in credentials and then give the id from credentials"; on the name of a scope "integrations should rather keep the uuid of a concrete secret, like a relation, and fetch it that way", and "let's design integrations exactly that way, credentials will change later, the app joins them in the implementation of the trait anyway, so we can do it now without a problem"; on one secret or three "three is better, I guess"; on the tokens "oh, then fine").

- **The module has no column for a client id, a secret, a redirect URI or a token.**
- **A person enters the three values of a client in the module of credentials,** as three secrets, and this module is given their UUIDs, kept in three columns of the client's row ([ADR-0002](0002-the-oauth-clients-table.md)).
- **The tokens of a connection have the id of the connection's row as their owner,** as machine secrets. Anna's id lies only in this module: to read her token the module finds her connection, e.g. `9b1c…`, and then asks for the token of `9b1c…`, so her connections with Google and with Instagram keep their tokens apart.
- **The trait has only what the module needs:** the values of a client by the UUIDs of its secrets, and writing, reading and deleting the tokens of a connection. Its names, its types and its errors are decided with the functions that use it; the first is `Secrets::read_secret` ([ADR-0009](0009-the-trait-of-secrets.md)).

## Why

- **One place for secrets:** encryption, keys and their rotation are the job of the module of credentials, and the application already has one.
- **A narrow trait:** this module can do only what it needs with the credentials, and how they are kept is the bridge's business.
- **Every value goes there,** not only the secret, because a client id or a domain in the clear would tell whose a tenant's UUID is, which the link boundary forbids.
- **A person enters the values of a client,** because a person also changes them, e.g. a new client secret from Google, and the module of credentials has versions for that; this module never sees a value it is given to keep.
- **The UUIDs of three secrets:** a relation to a concrete secret, not to a name, and each value a secret of its own, as a password is.
- **The connection as the owner of its tokens:** the module writes the tokens itself and rewrites them on every refresh, so they are machine secrets, and `zgm-credentials` already addresses them this way and deletes all of one owner at once.

## Consequences

- **`zgm-credentials` must change before a bridge to it can be written:** give the UUID of a secret when it is created, and read a secret by its UUID. Until then this module is built and tested with an implementation of the trait of its own.
- **The application writes a bridge** from the trait to its module of credentials.
- **A connection's row and its tokens live in two modules,** so writing both is not one transaction; what happens when one of the two writes fails is decided with the functions that write them.
- **SQL by hand on this module's tables shows no client id,** only UUIDs, providers and dates.
