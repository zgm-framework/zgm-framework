# Changelog

## 0.1.0 (unreleased)

The first version.

- **Integrations** (`TenantScope::add_client`, `OAuthClient`): an OAuth client of a tenant with a provider, `Provider::Google` or `Provider::Instagram`, kept as the UUIDs of its client id, client secret and redirect URI in a module of credentials; several of one provider in a tenant are allowed.
- **Connecting** (`IntegrationScope::start`, `IntegrationScope::finish`, `OAuthConnection`): the link to the consent screen with a new state, and PKCE for Google; a note of ten minutes; the way back bound to the tenant, the integration and the owner the application gives; the code exchanged for tokens, Instagram's of an hour at once for one of 60 days; the connection written, then its tokens, and connecting again keeping its id.
- **A valid token** (`IntegrationScope::access_token`, `AccessToken`): refreshed first with less than five minutes (Google) or 30 days (Instagram) left, one call at a time; the old token while it works when the provider does not answer.
- **Disconnecting** (`IntegrationScope::disconnect`): the access revoked at Google, then the tokens and the connection deleted; nothing deleted when Google does not answer; an owner with no connection is not an error.
- **Two loops in the background,** required by the builder (`run_jobs_in_background`, `Job`, `JobError`): the notes nobody came back for deleted every two minutes, and the tokens nobody asks for refreshed once a day, Instagram's in their last 30 days and Google's unused for five months; a connection that cannot be refreshed reported with itself.
- **The application's side** (`Secrets`, `Http`): four functions to reach a module of credentials and two to send requests, with a limit of 30 seconds of the module's own for each answer.
- **Three tables** the module creates itself (`migrate`), in the schema `zgm_integrations`, with its own history of migrations.
