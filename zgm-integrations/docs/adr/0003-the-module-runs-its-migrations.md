# ADR-0003: The `migrate` function creates the module's tables, and the migration history lives in the module's schema

> **Status:** accepted
> **Date:** 2026-11-28
> **Applies to:** `zgm-integrations` (`src/migrate.rs`, `migrations/`, `tests/migrate.rs`)

## Context

- **An application uses the module as a library** and needs a way to create its tables.
- **By default `sqlx` keeps the migration history in the `_sqlx_migrations` table in the `public` schema,** shared by everybody who uses it in that database. A migrator sees other users' entries there as its own migrations that it does not know, and fails with an error.
- **`zgm-limits`, `zgm-settings` and `zgm-iam` have the same need and solved it** with a `migrate` function and a history table in their own schema.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| **A. A `migrate(pool)` function in the module, with the history in `zgm_integrations._sqlx_migrations`** | the application calls one function; the module's migrations and the application's do not see each other; the same as in the other modules | one database account creates the tables and uses them |
| **B. The application copies the migration file into its own migrations** | the module has no migration code | every change to the module's schema requires manual work in every application |

## Decision

**A** (built with the first table on 2026-11-28, after the maintainer's "go on", as in the other modules).

- **`zgm_integrations::migrate(&pool)`** creates or updates the module's tables. The application calls it at deployment or at startup, before it uses anything else of the module.
- **Everything of the module lives in the `zgm_integrations` schema,** and the migration history lives in `zgm_integrations._sqlx_migrations`. This name cannot change after the first deployment.
- **The migrator creates the `zgm_integrations` schema,** so that it has a place to put the history. The migration file has `CREATE SCHEMA IF NOT EXISTS`, so it also works when run directly.
- **A migration error is `IntegrationsError::Migration`.**

## Why

- **The application has its own migrations.** Without a separate history table, its migrator and the module's migrator would each fail on the other's entries.
- **Checked by tests:** `migrate` on a database in which the application already has its own `_sqlx_migrations` with a migration unknown to the module succeeds and changes nothing in it. Three calls at once also succeed, the module's history has one entry, the table is in the module's schema, and nothing of the module lies outside it.

## Consequences

- **The account the application calls `migrate` with must be able to create a schema,** and it becomes the owner of the tables.
- **The module does not check at startup whether all migrations have been applied to the database.**
