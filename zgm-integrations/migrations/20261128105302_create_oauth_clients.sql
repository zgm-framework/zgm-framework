-- The schema of the module and its first table: the OAuth clients.

-- Everything of the module lives in its own schema. `zgm_integrations::migrate` creates it
-- before this file runs, to keep the history of migrations there; a plain run of the file
-- creates it here.
CREATE SCHEMA IF NOT EXISTS zgm_integrations;

-- Sets updated_at on every UPDATE. statement_timestamp(), not now(): now() is the start of the
-- transaction, so a long transaction would write a time earlier than rows created meanwhile.
CREATE FUNCTION zgm_integrations.set_updated_at()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at := statement_timestamp();
    RETURN NEW;
END;
$$;

-- An OAuth client: an application as it is registered with a provider such as Google or
-- Instagram, through which people connect their accounts. A client every company of an
-- application shares lies under a tenant of the application itself, as everything lies under
-- a tenant.
--
-- A row says that a tenant has a client with a provider, since when, and where its values lie.
-- What the provider gave (the client id and the secret) and the address it sends people back
-- to are three secrets in the module of credentials, which a person enters and changes there;
-- the row keeps only their UUIDs: this module keeps no credentials.
--
-- A tenant may have several clients with one provider, e.g. one Google client for Drive and
-- another for Ads. The module never picks a client by its provider: people always connect
-- through the id of a client.
--
-- Only the module's code writes this table, so the database keeps only the values it sets
-- itself.
CREATE TABLE zgm_integrations.oauth_clients (
    -- The identifier of the client, and the only one. A UUID v7 starts with the time, so new
    -- rows go to the end of the index, the way numbers from a sequence do.
    id                       uuid        PRIMARY KEY DEFAULT uuidv7(),

    -- The tenant, as a plain UUID: the tenants live in another module, so there is no foreign
    -- key, and a tenant deleted there leaves its rows here.
    tenant_id                uuid        NOT NULL,

    -- The provider, e.g. 'google' or 'instagram', as the module's code names it; only that
    -- code writes the column, so the database does not check the word.
    provider                 text        NOT NULL,

    -- The UUIDs of the three secrets of the client in the module of credentials, one value
    -- each: the client id, the client secret and the redirect URI. A new version of the client
    -- secret is a change there, not here. No foreign key, as the secrets live in another
    -- module, and nothing checks that they exist: reading one that does not is an error of the
    -- module of credentials, when the client is used.
    client_id_secret_id      uuid        NOT NULL,
    client_secret_secret_id  uuid        NOT NULL,
    redirect_uri_secret_id   uuid        NOT NULL,

    created_at               timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at               timestamptz NOT NULL DEFAULT statement_timestamp(),

    -- Unique because the id alone is. It is there so that a row of another table can point to
    -- a client together with its tenant, and the database refuses a link across tenants. Its
    -- index starts with the tenant, so it also finds the clients of one tenant.
    CONSTRAINT oauth_clients_tenant_id_id_unique UNIQUE (tenant_id, id)
);

CREATE TRIGGER touch_oauth_clients
    BEFORE UPDATE ON zgm_integrations.oauth_clients
    FOR EACH ROW EXECUTE FUNCTION zgm_integrations.set_updated_at();
