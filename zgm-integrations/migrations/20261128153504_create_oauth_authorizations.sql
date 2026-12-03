-- The authorizations begun and not yet finished.

-- A note the module keeps while a person is at the consent screen of a provider: e.g. from
-- 12:00, when Anna clicks "Connect Google", to 12:01, when Google sends her browser back. When
-- she is back, the application has only a code and a state, so the note says the rest: who
-- connects, through which integration, with which scopes, and the PKCE verifier. `start` writes
-- it, `finish` finds it by its state and deletes it, and the loop of background jobs deletes the
-- notes nobody came back for.
--
-- Internal: a note never leaves the module, so its key is a number. Only the module's code
-- writes the table, so the database keeps only the values it sets itself and the links between
-- rows.
CREATE TABLE zgm_integrations.oauth_authorizations (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,

    -- The tenant, as a plain UUID, the same as the tenant of the integration.
    tenant_id        uuid        NOT NULL,

    -- The integration the person connects through, e.g. the application's Google client. It
    -- knows its provider, and `finish` needs its secrets to exchange the code.
    oauth_client_id  uuid        NOT NULL,

    -- Whose the connection will be, e.g. Anna's id, as a plain UUID the application gives:
    -- who she is, only the application knows.
    owner_id         uuid        NOT NULL,

    -- The random text the link carries and the provider gives back unchanged; `finish` finds
    -- the note by it. In the clear: it is in the person's browser anyway, and alone it gives
    -- nothing.
    state            text        NOT NULL,

    -- The PKCE verifier, sent with the code to the provider by `finish`; NULL for a provider
    -- without PKCE, e.g. Instagram. In the clear: it lives minutes, and exchanging a code also
    -- takes the secret of the integration, which lies in the module of credentials.
    pkce_verifier    text,

    -- The scopes asked for, as the provider names them, e.g.
    -- {https://www.googleapis.com/auth/drive.file}.
    scopes           text[]      NOT NULL,

    -- When the note stops being valid, ten minutes after `start`: `finish` refuses a later
    -- one, and the loop deletes it.
    expires_at       timestamptz NOT NULL,

    created_at       timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at       timestamptz NOT NULL DEFAULT statement_timestamp(),

    -- `finish` finds a note by its state, and two notes never share one.
    CONSTRAINT oauth_authorizations_state_unique UNIQUE (state),

    -- The integration, under the same tenant: the database refuses a note that links tenants.
    -- A note goes with its integration, as it is of no use without it.
    CONSTRAINT oauth_authorizations_client_fkey FOREIGN KEY (tenant_id, oauth_client_id)
        REFERENCES zgm_integrations.oauth_clients (tenant_id, id) ON DELETE CASCADE
);

-- The notes of one integration, for the database when the integration is deleted.
CREATE INDEX oauth_authorizations_client_idx
    ON zgm_integrations.oauth_authorizations (tenant_id, oauth_client_id);

-- The notes past their time, for the loop of background jobs.
CREATE INDEX oauth_authorizations_expires_at_idx
    ON zgm_integrations.oauth_authorizations (expires_at);

CREATE TRIGGER touch_oauth_authorizations
    BEFORE UPDATE ON zgm_integrations.oauth_authorizations
    FOR EACH ROW EXECUTE FUNCTION zgm_integrations.set_updated_at();
