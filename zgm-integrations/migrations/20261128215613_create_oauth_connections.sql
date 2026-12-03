-- The connections of people with providers.

-- A connection: e.g. Anna, through the application's Google integration, with the scopes she
-- consented to, since 12:01. `finish` writes it; a later function gives a valid access token
-- through it, and disconnecting deletes it.
--
-- Its tokens are not here: they lie in the module of credentials as machine secrets whose
-- owner is the id of this row, e.g. `app | oauth_connection | 9b1c… | access_token`, and a
-- refresh overwrites them there. Only the module's code writes the table, so the database
-- keeps only the values it sets itself, the uniqueness and the links between rows.
CREATE TABLE zgm_integrations.oauth_connections (
    -- The application keeps it and names the connection by it later, so it is a UUID.
    id                       uuid        PRIMARY KEY DEFAULT uuidv7(),

    -- The tenant, as a plain UUID, the same as the tenant of the integration.
    tenant_id                uuid        NOT NULL,

    -- The integration the connection was made through, e.g. the application's Google client.
    -- A refresh needs its secrets.
    oauth_client_id          uuid        NOT NULL,

    -- Whose the connection is, e.g. Anna's id, as a plain UUID the application gives: who she
    -- is, only the application knows.
    owner_id                 uuid        NOT NULL,

    -- The scopes the person consented to, as the provider gave them back when the code was
    -- exchanged, e.g. only {https://www.googleapis.com/auth/drive.file} when Anna unticked the
    -- calendar: fewer than were asked for, if she chose so.
    scopes                   text[]      NOT NULL,

    -- When the access token stops working, e.g. an hour after the exchange for Google and 60
    -- days for Instagram, so that the module knows when to refresh without asking the module
    -- of credentials.
    access_token_expires_at  timestamptz NOT NULL,

    created_at               timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at               timestamptz NOT NULL DEFAULT statement_timestamp(),

    -- One connection of an owner through an integration: connecting again replaces its tokens
    -- and scopes. Two accounts of one provider are two owners the application gives. The index
    -- starts with the integration, so it also serves the foreign key below.
    CONSTRAINT oauth_connections_owner_unique UNIQUE (tenant_id, oauth_client_id, owner_id),

    -- The integration, under the same tenant: the database refuses a connection that links
    -- tenants. An integration with connections is not deleted: the database cannot reach the
    -- tokens in the module of credentials, which would stay there, still valid at the
    -- provider, so the application disconnects the connections first.
    CONSTRAINT oauth_connections_client_fkey FOREIGN KEY (tenant_id, oauth_client_id)
        REFERENCES zgm_integrations.oauth_clients (tenant_id, id) ON DELETE RESTRICT
);

CREATE TRIGGER touch_oauth_connections
    BEFORE UPDATE ON zgm_integrations.oauth_connections
    FOR EACH ROW EXECUTE FUNCTION zgm_integrations.set_updated_at();
