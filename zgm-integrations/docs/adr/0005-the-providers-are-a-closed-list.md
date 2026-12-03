# ADR-0005: The providers are a closed list in the module's code, `Provider::Google` and `Provider::Instagram` for now

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/provider.rs`)

## Context

- **The skeleton of OAuth is the same everywhere,** but every provider has its own addresses and quirks: Google gives a refresh token only with `access_type=offline`, and Instagram gives none at all, but a token of 60 days that is refreshed on its own.
- **The module connects with Google and Instagram first.**
- **The table keeps the provider as `text`,** not checked by the database ([ADR-0002](0002-the-oauth-clients-table.md)).

## Options considered

| Option | Pros | Cons |
|---|---|---|
| **A. A closed enum in the module's code, `Provider`** | the module knows the addresses and the quirks of every provider it accepts; a mistyped provider does not compile | a new provider is a new version of the module |
| **B. Any text, e.g. `"google"`, with the addresses and the behaviour given by the application** | the application can add any provider | the application describes each provider itself; the module cannot know the quirks of one it never saw |

## Decision

**A** (decided by the maintainer on 2026-11-28: "yes, the closed enum, with google and instagram for now").

- **`Provider` has `Google` and `Instagram`.** It is `#[non_exhaustive]`, so that a provider added in a later version does not break a `match` of the application.
- **The table keeps the word `google` or `instagram`,** written only by the module's code.

## Why

- **The module must know every provider it accepts:** a provider it does not know could not be used anyway, so accepting one would only move the error to the first connection.

## Consequences

- **A new provider is a new variant and a new version of the module,** with its description.
- **A word in the table the module does not know,** which only SQL written by hand can write, is an error when the module reads it; how it is reported is decided with the first function that reads a client.
