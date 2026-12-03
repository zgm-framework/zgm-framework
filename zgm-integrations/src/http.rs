//! The requests the module sends to providers, through the application.

use std::error::Error;
use std::fmt;

use async_trait::async_trait;

/// How the module sends a request to a provider, e.g. the exchange of a code for tokens at
/// Google. The application gives an implementation to the builder of
/// [`Integrations`](crate::Integrations), usually a few lines that hand the call on to an HTTP
/// client; this module depends on none.
///
/// ```ignore
/// struct AppHttp(zgm_http_client::HttpClient);
///
/// #[async_trait]
/// impl zgm_integrations::Http for AppHttp {
///     async fn post_form(&self, address: &str, form: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
///         let answer = self.0.post_form(address).form(form.iter().copied()).call().await;
///         let answer = answer.map_err(HttpError::new)?;
///         Ok(HttpAnswer { status: answer.status(), body: answer.into_body() })
///     }
///
///     async fn get(&self, address: &str, query: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
///         let answer = self.0.get(address).query(query.iter().copied()).call().await;
///         let answer = answer.map_err(HttpError::new)?;
///         Ok(HttpAnswer { status: answer.status(), body: answer.into_body() })
///     }
/// }
/// ```
///
/// - **Every answer is given back, whatever its status,** e.g. a `400` of Google with
///   `{"error":"invalid_grant"}`: the module reads it itself.
/// - **No redirect is followed,** so that a form with a client secret is not sent on to
///   another address.
/// - **A request is sent again only when it surely did not reach the provider,** e.g. the
///   connection was refused: a code works once, and a second exchange of it is refused.
/// - **Each request has a limit of time of the module,** 30 seconds, whatever the
///   implementation's own; one that runs out is [`IntegrationsError::TimedOut`](crate::IntegrationsError::TimedOut).
///
/// `zgm-http-client` keeps the first three by itself.
#[async_trait]
pub trait Http: Send + Sync + 'static {
    /// Sends a `POST` to the address with the fields as a form
    /// (`application/x-www-form-urlencoded`), in their order, and gives back the answer.
    ///
    /// An error, e.g. the provider could not be reached, is the error of the operation: the
    /// caller gets [`IntegrationsError::Http`](crate::IntegrationsError::Http).
    async fn post_form(
        &self,
        address: &str,
        form: &[(&str, &str)],
    ) -> Result<HttpAnswer, HttpError>;

    /// Sends a `GET` to the address with the fields encoded in its query, in their order, and
    /// gives back the answer, e.g. Instagram's exchange of a token of an hour for one of 60
    /// days.
    ///
    /// An error is the error of the operation, as with [`post_form`](Self::post_form).
    async fn get(&self, address: &str, query: &[(&str, &str)]) -> Result<HttpAnswer, HttpError>;
}

/// The answer of a provider: its status and its body, e.g. `200` and
/// `{"access_token":"ya29…",…}`.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpAnswer {
    /// The status, e.g. `200` or `400`.
    pub status: u16,
    /// The body, as it came.
    pub body: Vec<u8>,
}

/// The status and the length of the body, not the body, which may hold a token.
impl fmt::Debug for HttpAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HttpAnswer")
            .field("status", &self.status)
            .field("body_length", &self.body.len())
            .finish()
    }
}

/// Why [`Http`] could not give an answer. It wraps the implementation's own error.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct HttpError(Box<dyn Error + Send + Sync>);

impl HttpError {
    /// Wraps the error of an implementation.
    pub fn new(error: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self(error.into())
    }
}
