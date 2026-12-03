//! What the module does with one integration of a tenant.

use std::time::Duration;

use sqlx::PgConnection;
use uuid::Uuid;

use crate::access_token::AccessToken;
use crate::error::IntegrationsError;
use crate::exchange::{self, Exchange};
use crate::integrations::Integrations;
use crate::link::{self, Link};
use crate::oauth_connection::OAuthConnection;
use crate::provider::Provider;
use crate::refresh::{self, ACCESS_TOKEN, CONNECTION_OWNER_TYPE, REFRESH_TOKEN};
use crate::repository::{self, ConnectionRow, NewAuthorization, NewConnection, Waiting};

/// How long a note of an authorization waits for the person to come back from the consent
/// screen: ten minutes, as long as RFC 6749 lets a code live (ADR-0007).
const AUTHORIZATION_LIFETIME: Duration = Duration::from_mins(10);

/// The module with one integration of a tenant, e.g. the application's Google client: every
/// function of an integration hangs from here, as those of one user in `zgm-iam`. Given without
/// asking the database; the first function called says whether the integration exists.
#[derive(Debug, Clone)]
pub struct IntegrationScope {
    integrations: Integrations,
    tenant_id: Uuid,
    integration_id: Uuid,
}

#[bon::bon]
impl IntegrationScope {
    pub(crate) fn new(integrations: Integrations, tenant_id: Uuid, integration_id: Uuid) -> Self {
        Self {
            integrations,
            tenant_id,
            integration_id,
        }
    }

    /// Starts a connection of a person through the integration and gives the link to the
    /// consent screen of its provider, to which the application sends the person's browser,
    /// e.g. Anna's, who clicked "Connect Google":
    ///
    /// ```ignore
    /// let link = in_app
    ///     .integration_id(google.id)
    ///     .start()
    ///     .owner_id(anna_id)
    ///     .scopes(["https://www.googleapis.com/auth/drive.file"])
    ///     .call()
    ///     .await?;
    /// ```
    ///
    /// `owner_id` is whose the connection will be, a plain UUID only the application knows the
    /// meaning of. The scopes are the provider's own words, given as they are: the module does
    /// not check them, and the provider refuses one it does not know on its consent screen.
    ///
    /// The client id and the redirect URI are read through the application's
    /// [`Secrets`](crate::Secrets), by the UUIDs the integration keeps. The state, and for a
    /// provider with PKCE the verifier, are new random values; a note keeps them, with the
    /// owner and the scopes, for ten minutes, by the clock of the database, and the person's
    /// way back finds it by the state.
    ///
    /// Nothing is written when no scope is given ([`IntegrationsError::NoScopes`], and nothing
    /// is read), when the tenant has no such integration ([`IntegrationsError::NoSuchIntegration`],
    /// and no secret is read), when the database holds a provider the module does not know
    /// ([`IntegrationsError::UnknownProvider`]), when a secret cannot be read
    /// ([`IntegrationsError::Secrets`]), when the operating system gives no random bytes
    /// ([`IntegrationsError::NoRandomness`]), or when the database fails
    /// ([`IntegrationsError::Database`]).
    #[builder]
    pub async fn start(
        &self,
        owner_id: Uuid,
        #[builder(with = |scopes: impl IntoIterator<Item = impl Into<String>>| {
            scopes.into_iter().map(Into::into).collect()
        })]
        scopes: Vec<String>,
    ) -> Result<String, IntegrationsError> {
        if scopes.is_empty() {
            return Err(IntegrationsError::NoScopes);
        }
        let client = {
            let mut connection = self.integrations.pool().acquire().await?;
            repository::select_client(&mut connection, self.tenant_id, self.integration_id)
                .await?
                .ok_or(IntegrationsError::NoSuchIntegration)?
        };
        let provider = Provider::from_word(&client.provider)
            .ok_or(IntegrationsError::UnknownProvider(client.provider))?;
        // No connection is held while the secrets are read, which may take a call over the
        // network.
        let secrets = self.integrations.secrets();
        let client_id = secrets
            .read_secret(self.tenant_id, client.secrets.client_id)
            .await?;
        let redirect_uri = secrets
            .read_secret(self.tenant_id, client.secrets.redirect_uri)
            .await?;

        let description = provider.description();
        let state = link::random_text()?;
        let pkce_verifier = if description.pkce {
            Some(link::random_text()?)
        } else {
            None
        };
        let note = NewAuthorization {
            tenant_id: self.tenant_id,
            oauth_client_id: self.integration_id,
            owner_id,
            state: &state,
            pkce_verifier: pkce_verifier.as_deref(),
            scopes: &scopes,
        };
        let mut connection = self.integrations.pool().acquire().await?;
        repository::insert_authorization(&mut connection, &note, AUTHORIZATION_LIFETIME).await?;

        Ok(link::consent_link(
            description,
            &Link {
                client_id: &client_id,
                redirect_uri: &redirect_uri,
                scopes: &scopes,
                state: &state,
                pkce_verifier: pkce_verifier.as_deref(),
            },
        ))
    }

    /// Finishes the connection a person started with [`start`](Self::start), when the
    /// provider sends their browser back to the redirect URI with a code and the state, e.g.
    /// Anna's to `/back/google?code=4/0Ab…&state=…` at 12:01, and gives the connection:
    ///
    /// ```ignore
    /// let connection = in_app
    ///     .integration_id(google.id)
    ///     .finish()
    ///     .owner_id(anna_id)            // who is signed in, by the application
    ///     .state(state)
    ///     .code(code)
    ///     .call()
    ///     .await?;
    /// ```
    ///
    /// The integration and the owner are the application's, as in `start`: whose browser came
    /// back, and to which redirect URI. When the way back has no code, e.g.
    /// `?error=access_denied&state=…` after Anna clicked "Cancel", `finish` is not called; the
    /// note goes with the loop of background jobs.
    ///
    /// In order, each step on its own, with no transaction around them:
    ///
    /// 1. **The note is taken,** in one statement, only when its state, tenant, integration and
    ///    owner are these and its ten minutes have not run out; otherwise
    ///    [`IntegrationsError::NoSuchAuthorization`], nothing is deleted, nothing read or
    ///    sent. A state is taken once.
    /// 2. **The client id, the client secret and the redirect URI are read** through the
    ///    application's [`Secrets`](crate::Secrets).
    /// 3. **The code is exchanged at the provider** through the application's
    ///    [`Http`](crate::Http), with the PKCE verifier of the note, if it has one; Instagram's
    ///    token of an hour is exchanged at once for one of 60 days. Each request waits 30
    ///    seconds at most and is not sent again: a code works once.
    /// 4. **The connection is written,** or the one the owner has through the integration gets
    ///    the new scopes and time of its token, keeping its id.
    /// 5. **The tokens are written through [`Secrets`](crate::Secrets),** with the connection
    ///    as their owner: `access_token`, and `refresh_token` for a provider that gives one.
    ///
    /// The scopes of the connection are those the provider gave back, which may be fewer than
    /// were asked for. When anything fails, the person clicks "Connect" again: the note is
    /// gone after step 1, and a new one writes the same connection again. A failure after step
    /// 4 leaves the connection without its tokens, never tokens without a connection.
    ///
    /// Errors: [`IntegrationsError::NoSuchAuthorization`];
    /// [`IntegrationsError::UnknownProvider`] for a word only SQL by hand can write;
    /// [`IntegrationsError::Secrets`]; [`IntegrationsError::Http`] when no answer came,
    /// [`IntegrationsError::TimedOut`] when none came in 30 seconds,
    /// [`IntegrationsError::ProviderRefused`] for another status than one of success, e.g.
    /// `400` with `invalid_grant`, and [`IntegrationsError::UnexpectedAnswer`] for one without
    /// what the module needs, e.g. Google's without a refresh token; nothing is written after
    /// any of these. [`IntegrationsError::Database`] when the database fails.
    #[builder]
    pub async fn finish(
        &self,
        owner_id: Uuid,
        /// The state of the way back, `?state=…`.
        #[builder(into)]
        state: String,
        /// The code of the way back, `?code=…`.
        #[builder(into)]
        code: String,
    ) -> Result<OAuthConnection, IntegrationsError> {
        let taken = {
            let mut connection = self.integrations.pool().acquire().await?;
            repository::take_authorization(
                &mut connection,
                self.tenant_id,
                self.integration_id,
                owner_id,
                &state,
            )
            .await?
            .ok_or(IntegrationsError::NoSuchAuthorization)?
        };
        let client = taken.client;
        let provider = Provider::from_word(&client.provider)
            .ok_or(IntegrationsError::UnknownProvider(client.provider))?;

        // No connection of the pool is held from here to the writing of the connection: the
        // secrets and the provider may take calls over the network.
        let secrets = self.integrations.secrets();
        let client_id = secrets
            .read_secret(self.tenant_id, client.secrets.client_id)
            .await?;
        let client_secret = secrets
            .read_secret(self.tenant_id, client.secrets.client_secret)
            .await?;
        let redirect_uri = secrets
            .read_secret(self.tenant_id, client.secrets.redirect_uri)
            .await?;
        let tokens = exchange::exchange_code(
            self.integrations.http(),
            provider,
            &Exchange {
                client_id: &client_id,
                client_secret: &client_secret,
                redirect_uri: &redirect_uri,
                code: &code,
                pkce_verifier: taken.pkce_verifier.as_deref(),
            },
        )
        .await?;

        let id = {
            let mut connection = self.integrations.pool().acquire().await?;
            repository::upsert_connection(
                &mut connection,
                &NewConnection {
                    tenant_id: self.tenant_id,
                    oauth_client_id: self.integration_id,
                    owner_id,
                    scopes: &tokens.scopes,
                    access_token_lifetime: tokens.expires_in,
                },
            )
            .await?
        };
        secrets
            .write_secret(
                self.tenant_id,
                CONNECTION_OWNER_TYPE,
                id,
                ACCESS_TOKEN,
                &tokens.access_token,
            )
            .await?;
        if let Some(refresh_token) = &tokens.refresh_token {
            secrets
                .write_secret(
                    self.tenant_id,
                    CONNECTION_OWNER_TYPE,
                    id,
                    REFRESH_TOKEN,
                    refresh_token,
                )
                .await?;
        }

        Ok(OAuthConnection {
            id,
            tenant_id: self.tenant_id,
            integration_id: self.integration_id,
            owner_id,
            scopes: tokens.scopes,
        })
    }

    /// A valid access token of the owner's connection through the integration, e.g. Anna's
    /// with Google, which the application sends to the provider's API itself:
    ///
    /// ```ignore
    /// let token = in_app
    ///     .integration_id(google.id)
    ///     .access_token()
    ///     .owner_id(anna_id)
    ///     .call()
    ///     .await?;
    /// // token.as_str() == "ya29…"
    /// ```
    ///
    /// A token with more time left than the margin of its provider, five minutes for Google
    /// and 30 days for Instagram, is read through the application's
    /// [`Secrets`](crate::Secrets), and nothing is sent. One with less, or one that has run
    /// out, is refreshed first, through the application's [`Http`](crate::Http): Google's
    /// with the refresh token, Instagram's with itself. The connection is locked in the
    /// database while it is refreshed; the new token is written through `Secrets`, with a new
    /// refresh token if the provider gives one, then the new time of the token in the
    /// database. A refresh does not change the scopes of the connection.
    ///
    /// When another call is refreshing the same token at the same moment, this one sends
    /// nothing: it gives the old token at once when that still works, and otherwise waits for
    /// the other call and gives the token it got.
    ///
    /// When the provider does not answer, in 30 seconds, or answers `429` or a `5xx`, the old
    /// token is given while it still works, and the next call tries again; nothing is written.
    ///
    /// Errors: [`IntegrationsError::NotConnected`] when the owner has no connection through
    /// the integration of the tenant, with nothing read or sent;
    /// [`IntegrationsError::ProviderRefused`] when the provider refuses, e.g. `400` with
    /// `invalid_grant` after Anna took the access back in the settings of her account: the
    /// connection stays as it is, the next call asks the provider again, and Anna connects
    /// again with [`start`](Self::start) and [`finish`](Self::finish);
    /// [`IntegrationsError::Http`], [`IntegrationsError::TimedOut`] or `ProviderRefused` when
    /// the provider does not answer and the old token has run out;
    /// [`IntegrationsError::UnexpectedAnswer`] for an answer without the token or its time;
    /// [`IntegrationsError::NotRefreshed`] after waiting for another call that got no new
    /// token; [`IntegrationsError::Secrets`] when a secret cannot be read or the new token
    /// cannot be written, and then the time of the token stays, so the next call refreshes it
    /// again; [`IntegrationsError::UnknownProvider`] for a word only SQL by hand can write;
    /// [`IntegrationsError::Database`] when the database fails.
    #[builder]
    pub async fn access_token(&self, owner_id: Uuid) -> Result<AccessToken, IntegrationsError> {
        let found = {
            let mut connection = self.integrations.pool().acquire().await?;
            repository::select_connection(
                &mut connection,
                self.tenant_id,
                self.integration_id,
                owner_id,
            )
            .await?
            .ok_or(IntegrationsError::NotConnected)?
        };
        let provider = Provider::from_word(&found.client.provider)
            .ok_or_else(|| IntegrationsError::UnknownProvider(found.client.provider.clone()))?;
        let margin = provider.description().refresh_margin.as_secs_f64();
        if found.seconds_left >= margin {
            return self.stored_access_token(found.id).await;
        }

        let mut transaction = self.integrations.pool().begin().await?;
        let token = self
            .access_token_locked(&mut transaction, provider, &found, margin)
            .await;
        match &token {
            Ok(_) => transaction.commit().await?,
            // A rollback that fails leaves the connection of the pool broken, and the database
            // ends its transaction with it; the error of the call is the one to give.
            Err(_) => drop(transaction.rollback().await),
        }
        token
    }

    /// The access token of a connection whose token has less time left than the margin, in a
    /// transaction that locks the connection, or finds it locked by another call.
    async fn access_token_locked(
        &self,
        transaction: &mut PgConnection,
        provider: Provider,
        found: &ConnectionRow,
        margin: f64,
    ) -> Result<AccessToken, IntegrationsError> {
        let locked =
            repository::lock_connection(transaction, self.tenant_id, found.id, Waiting::No).await?;
        match locked {
            // Another call refreshed it between the two reads.
            Some(seconds_left) if seconds_left >= margin => {
                self.stored_access_token(found.id).await
            }
            Some(seconds_left) => {
                let refreshed = refresh::refresh(
                    &self.integrations,
                    transaction,
                    self.tenant_id,
                    provider,
                    found,
                )
                .await;
                match refreshed {
                    // The provider did not answer, and the old token still works.
                    Err(error) if exchange::no_answer(&error) && seconds_left > 0.0 => {
                        self.stored_access_token(found.id).await
                    }
                    refreshed => refreshed,
                }
            }
            // Another call is refreshing it now, and the old one still works.
            None if found.seconds_left > 0.0 => self.stored_access_token(found.id).await,
            None => {
                let after_waiting = repository::lock_connection(
                    transaction,
                    self.tenant_id,
                    found.id,
                    Waiting::Yes,
                )
                .await?;
                match after_waiting {
                    Some(seconds_left) if seconds_left > 0.0 => {
                        self.stored_access_token(found.id).await
                    }
                    Some(_) => Err(IntegrationsError::NotRefreshed),
                    // Disconnected while this call waited.
                    None => Err(IntegrationsError::NotConnected),
                }
            }
        }
    }

    /// The access token of a connection as the module of credentials holds it.
    async fn stored_access_token(
        &self,
        connection_id: Uuid,
    ) -> Result<AccessToken, IntegrationsError> {
        refresh::stored_access_token(&self.integrations, self.tenant_id, connection_id).await
    }

    /// Ends the owner's connection through the integration, e.g. when Anna clicks "Disconnect
    /// Google":
    ///
    /// ```ignore
    /// in_app
    ///     .integration_id(google.id)
    ///     .disconnect()
    ///     .owner_id(anna_id)
    ///     .call()
    ///     .await?;
    /// ```
    ///
    /// In a transaction that locks the connection, waiting for a refresh of its token to end:
    ///
    /// 1. **The access is revoked at the provider,** for one that offers it, e.g. Google: its
    ///    refresh token is sent to the address of revocation through the application's
    ///    [`Http`](crate::Http). A refusal, e.g. `400` for a token that works no more, as when
    ///    Anna took the access back herself, means there is no access left to revoke, and the
    ///    connection ends. A connection whose refresh token cannot be read, e.g. one left
    ///    without its tokens by [`finish`](Self::finish), sends nothing. Instagram offers no
    ///    revocation: its token is only forgotten.
    /// 2. **The tokens are deleted** through the application's [`Secrets`](crate::Secrets).
    /// 3. **The connection is deleted.**
    ///
    /// An owner with no connection through the integration is not an error: there is nothing
    /// to end, e.g. after a second click in another tab, and nothing is read or sent.
    ///
    /// Errors, and the connection stays with its tokens: [`IntegrationsError::Http`],
    /// [`IntegrationsError::TimedOut`], or [`IntegrationsError::ProviderRefused`] with `429` or
    /// a `5xx`, when the provider does not answer, as it is not known whether the access was
    /// revoked; the person clicks again. [`IntegrationsError::Secrets`] when the tokens cannot
    /// be deleted: the connection stays, its access already revoked, and the next call ends it.
    /// [`IntegrationsError::UnknownProvider`] for a word only SQL by hand can write;
    /// [`IntegrationsError::Database`] when the database fails.
    #[builder]
    pub async fn disconnect(&self, owner_id: Uuid) -> Result<(), IntegrationsError> {
        let mut transaction = self.integrations.pool().begin().await?;
        let ended = self.disconnect_locked(&mut transaction, owner_id).await;
        match &ended {
            Ok(()) => transaction.commit().await?,
            // A rollback that fails leaves the connection of the pool broken, and the database
            // ends its transaction with it; the error of the call is the one to give.
            Err(_) => drop(transaction.rollback().await),
        }
        ended
    }

    /// Ends the connection of an owner in a transaction that locks it.
    async fn disconnect_locked(
        &self,
        transaction: &mut PgConnection,
        owner_id: Uuid,
    ) -> Result<(), IntegrationsError> {
        let locked = repository::lock_connection_of_owner(
            transaction,
            self.tenant_id,
            self.integration_id,
            owner_id,
        )
        .await?;
        let Some((id, word)) = locked else {
            return Ok(());
        };
        let provider =
            Provider::from_word(&word).ok_or(IntegrationsError::UnknownProvider(word))?;
        let secrets = self.integrations.secrets();

        if let Some(revoke_url) = provider.description().revoke_url {
            let refresh_token = secrets
                .read_secret_of_owner(self.tenant_id, CONNECTION_OWNER_TYPE, id, REFRESH_TOKEN)
                .await;
            // A token that cannot be read is not sent; deleting the tokens below fails when the
            // module of credentials is not reached at all.
            if let Ok(refresh_token) = refresh_token {
                match exchange::revoke(self.integrations.http(), revoke_url, &refresh_token).await {
                    Ok(()) => {}
                    // A refusal: the token works no more, so there is no access to revoke.
                    Err(error @ IntegrationsError::ProviderRefused { .. })
                        if !exchange::no_answer(&error) => {}
                    Err(error) => return Err(error),
                }
            }
        }

        secrets
            .delete_secrets_of_owner(self.tenant_id, CONNECTION_OWNER_TYPE, id)
            .await?;
        repository::delete_connection(transaction, self.tenant_id, id).await?;
        Ok(())
    }
}
