//! The client and the requests it sends.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use bon::bon;
use reqwest::Url;
use reqwest::header::RETRY_AFTER;
use reqwest::redirect::Policy;

use crate::error::{HttpClientError, points_inside};
use crate::inside::{OutsideOnly, is_inside};
use crate::response::Response;
use crate::retry::{Retry, pause, wait_before};

/// How long connecting may take unless the builder is given another limit.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a whole request may take unless the builder is given another limit.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How many bytes of the body of an answer the client reads unless the builder is given
/// another limit: 1 MiB, some two thousand times an answer of Google with tokens.
const MAX_ANSWER_SIZE: u64 = 1024 * 1024;

/// An HTTP client with its protections always on (see the [crate]'s documentation).
///
/// It is made once and cloned where it is needed; the clones share their connections.
#[derive(Clone, Debug)]
pub struct HttpClient {
    client: reqwest::Client,
    max_answer_size: u64,
    /// Always true, but in the tests of this crate, whose servers are on 127.0.0.1.
    refuses_inside: bool,
}

/// The limits of a client, given to its builder or the defaults.
pub(crate) struct Limits {
    pub(crate) connect_timeout: Duration,
    pub(crate) timeout: Duration,
    pub(crate) max_answer_size: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect_timeout: CONNECT_TIMEOUT,
            timeout: TIMEOUT,
            max_answer_size: MAX_ANSWER_SIZE,
        }
    }
}

#[bon]
impl HttpClient {
    /// Makes a client.
    ///
    /// ```no_run
    /// # fn example() -> Result<(), zgm_http_client::HttpClientError> {
    /// use std::time::Duration;
    /// use zgm_http_client::HttpClient;
    ///
    /// let client = HttpClient::builder().build()?;
    /// // Or with other limits, e.g. for a big file sent or fetched:
    /// let patient = HttpClient::builder()
    ///     .timeout(Duration::from_mins(5))
    ///     .max_answer_size(100 * 1024 * 1024)
    ///     .build()?;
    /// # Ok(()) }
    /// ```
    #[builder]
    pub fn new(
        /// How long connecting to a server may take; 5 seconds unless given.
        #[builder(default = CONNECT_TIMEOUT)]
        connect_timeout: Duration,
        /// How long a whole request may take, from connecting to the last byte of the answer;
        /// 30 seconds unless given.
        #[builder(default = TIMEOUT)]
        timeout: Duration,
        /// How many bytes of the body of an answer the client reads; a longer answer is the
        /// error [`HttpClientError::TooBig`]. 1 MiB unless given.
        #[builder(default = MAX_ANSWER_SIZE)]
        max_answer_size: u64,
    ) -> Result<Self, HttpClientError> {
        let limits = Limits {
            connect_timeout,
            timeout,
            max_answer_size,
        };
        Self::made(limits, Vec::new(), true)
    }

    /// Sends a form with `POST`, as `application/x-www-form-urlencoded`, and gives the answer,
    /// whatever its status, unless the status is one of `error_statuses` or the answer is longer
    /// than the client reads.
    ///
    /// ```no_run
    /// # async fn example(client: zgm_http_client::HttpClient)
    /// # -> Result<(), zgm_http_client::HttpClientError> {
    /// let answer = client
    ///     .post_form("https://oauth2.googleapis.com/token")
    ///     .form([("code", "4/0Ab…"), ("grant_type", "authorization_code")])
    ///     .call()
    ///     .await?;
    /// // e.g. 200 and {"access_token":"ya29…",…}, or 400 and {"error":"invalid_grant"}
    /// println!("{}: {}", answer.status(), String::from_utf8_lossy(answer.body()));
    /// # Ok(()) }
    /// ```
    ///
    /// A request without a form does not compile:
    ///
    /// ```compile_fail
    /// # async fn example(client: zgm_http_client::HttpClient) {
    /// let answer = client
    ///     .post_form("https://oauth2.googleapis.com/token")
    ///     .call()
    ///     .await;
    /// # }
    /// ```
    #[builder]
    pub async fn post_form(
        &self,
        /// The address, of HTTPS, e.g. `https://oauth2.googleapis.com/token`.
        #[builder(start_fn)]
        address: &str,
        /// The fields of the form, sent in their order, e.g.
        /// `[("code", "4/0Ab…"), ("grant_type", "authorization_code")]`.
        #[builder(with = |fields: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>| {
            fields.into_iter().map(|(name, value)| (name.into(), value.into())).collect()
        })]
        form: Vec<(String, String)>,
        /// The statuses that make an error, [`HttpClientError::Status`], rather than an answer,
        /// e.g. `400..=599` or `[500, 502, 503]`; none unless given.
        #[builder(default, with = |statuses: impl IntoIterator<Item = u16>| statuses.into_iter().collect())]
        error_statuses: Vec<u16>,
        /// How many times more to send the request when the server surely did not do it, e.g.
        /// `Retry::times(3)`; never unless given. See [`Retry`].
        retry: Option<Retry>,
    ) -> Result<Response, HttpClientError> {
        let address = self.checked(address)?;
        let request = || self.client.post(address.clone()).form(&form);
        self.answer_to(request, &error_statuses, retry.as_ref())
            .await
    }

    /// Sends a request with `GET`, with the fields of `query` in its address, and gives the
    /// answer, whatever its status, unless the status is one of `error_statuses` or the answer
    /// is longer than the client reads.
    ///
    /// ```no_run
    /// # async fn example(client: zgm_http_client::HttpClient)
    /// # -> Result<(), zgm_http_client::HttpClientError> {
    /// // Instagram's exchange of a token of an hour for one of 60 days.
    /// let answer = client
    ///     .get("https://graph.instagram.com/access_token")
    ///     .query([
    ///         ("grant_type", "ig_exchange_token"),
    ///         ("client_secret", "…"),
    ///         ("access_token", "…"),
    ///     ])
    ///     .call()
    ///     .await?;
    /// // e.g. 200 and {"access_token":"IGQ…","token_type":"bearer","expires_in":5183944}
    /// # Ok(()) }
    /// ```
    #[builder]
    pub async fn get(
        &self,
        /// The address, of HTTPS, e.g. `https://graph.instagram.com/access_token`.
        #[builder(start_fn)]
        address: &str,
        /// The fields of the address, encoded by the client and put in their order after the
        /// ones the address already has, if any, e.g.
        /// `[("grant_type", "ig_exchange_token"), ("access_token", "…")]`; none unless given.
        #[builder(default, with = |fields: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>| {
            fields.into_iter().map(|(name, value)| (name.into(), value.into())).collect()
        })]
        query: Vec<(String, String)>,
        /// The statuses that make an error, [`HttpClientError::Status`], rather than an answer,
        /// e.g. `400..=599` or `[500, 502, 503]`; none unless given.
        #[builder(default, with = |statuses: impl IntoIterator<Item = u16>| statuses.into_iter().collect())]
        error_statuses: Vec<u16>,
        /// How many times more to send the request when the server surely did not do it, e.g.
        /// `Retry::times(3)`; never unless given. See [`Retry`]: a `GET` is tried again as a
        /// `POST` is, as some APIs change things with it, e.g. Instagram's exchange of a token.
        retry: Option<Retry>,
    ) -> Result<Response, HttpClientError> {
        let mut address = self.checked(address)?;
        if !query.is_empty() {
            address.query_pairs_mut().extend_pairs(&query);
        }
        let request = || self.client.get(address.clone());
        self.answer_to(request, &error_statuses, retry.as_ref())
            .await
    }
}

impl HttpClient {
    /// The address of a request, once it is one of HTTPS and not written inside a network;
    /// nothing is sent otherwise.
    fn checked(&self, address: &str) -> Result<Url, HttpClientError> {
        let address = Url::parse(address).map_err(|_| HttpClientError::NotAnAddress)?;
        if address.scheme() != "https" {
            return Err(HttpClientError::NotHttps);
        }
        // An address written as such reaches no resolver, so it is checked here.
        if self.refuses_inside && written_address(&address).is_some_and(is_inside) {
            return Err(HttpClientError::InsideAddress);
        }
        Ok(address)
    }

    /// Sends the request `request` makes, as `retry` allows, reads the answer of the last try
    /// and makes it an error when its status is one of `error_statuses`.
    async fn answer_to(
        &self,
        request: impl Fn() -> reqwest::RequestBuilder,
        error_statuses: &[u16],
        retry: Option<&Retry>,
    ) -> Result<Response, HttpClientError> {
        let answer = self.sent(request, retry).await?;
        let status = answer.status().as_u16();
        let body = self.read_body(status, answer).await?;

        let response = Response::new(status, body);
        if error_statuses.contains(&status) {
            Err(HttpClientError::Status(response))
        } else {
            Ok(response)
        }
    }

    /// Sends the request, and again while `retry` allows it, and gives what the last try gave.
    /// Each try has the limits of time of the client, and the pauses come on top of them.
    async fn sent(
        &self,
        request: impl Fn() -> reqwest::RequestBuilder,
        retry: Option<&Retry>,
    ) -> Result<reqwest::Response, HttpClientError> {
        let times_more = retry.map_or(0, Retry::times_more);
        let mut tried_again = 0;
        loop {
            let sent = request().send().await;
            let left = tried_again < times_more;
            let wait = match (&sent, retry) {
                (Err(error), Some(_)) if left && could_not_connect(error) => {
                    Some(pause(tried_again + 1))
                }
                (Ok(answer), Some(retry))
                    if left && retry.tries_again_on(answer.status().as_u16()) =>
                {
                    // A value that is not text is not read, as one that is not a number.
                    let retry_after = answer
                        .headers()
                        .get(RETRY_AFTER)
                        .map(|value| value.to_str().unwrap_or_default());
                    wait_before(tried_again + 1, retry_after)
                }
                _ => None,
            };
            let Some(wait) = wait else {
                return sent.map_err(HttpClientError::of_request);
            };
            // An answer tried again is dropped unread, which closes its connection.
            drop(sent);
            tokio::time::sleep(wait).await;
            tried_again += 1;
        }
    }

    /// Reads the body of an answer up to the limit, piece by piece. An answer that says
    /// beforehand it is longer is refused without reading; dropping it closes the connection.
    async fn read_body(
        &self,
        status: u16,
        mut answer: reqwest::Response,
    ) -> Result<Vec<u8>, HttpClientError> {
        let too_big = HttpClientError::TooBig {
            status,
            limit: self.max_answer_size,
        };
        if answer
            .content_length()
            .is_some_and(|length| length > self.max_answer_size)
        {
            return Err(too_big);
        }
        let mut body = Vec::new();
        while let Some(piece) = answer.chunk().await.map_err(HttpClientError::of_request)? {
            if (body.len() + piece.len()) as u64 > self.max_answer_size {
                return Err(too_big);
            }
            body.extend_from_slice(&piece);
        }
        Ok(body)
    }

    /// The client of `reqwest` with the protections on, trusting the list of authorities of
    /// the system and, only in the tests of this crate, one more, and reaching inside a
    /// network.
    fn made(
        limits: Limits,
        more_authorities: Vec<reqwest::Certificate>,
        refuses_inside: bool,
    ) -> Result<Self, HttpClientError> {
        let mut builder = reqwest::Client::builder()
            // A second guard behind the check in `post_form`.
            .https_only(true)
            .redirect(Policy::none())
            // Neither the variables such as `HTTPS_PROXY` nor the settings of the system.
            .no_proxy()
            .connect_timeout(limits.connect_timeout)
            .timeout(limits.timeout)
            .user_agent(concat!("zgm-http-client/", env!("CARGO_PKG_VERSION")));
        if !more_authorities.is_empty() {
            builder = builder.tls_certs_merge(more_authorities);
        }
        if refuses_inside {
            builder = builder.dns_resolver(Arc::new(OutsideOnly));
        }
        builder
            .build()
            .map(|client| Self {
                client,
                max_answer_size: limits.max_answer_size,
                refuses_inside,
            })
            .map_err(HttpClientError::Setup)
    }

    /// A client that trusts, besides the list of the system, the test authority of a server on
    /// 127.0.0.1, and reaches it. Only the tests of this crate see it.
    #[cfg(test)]
    pub(crate) fn trusting(authority: &[u8], limits: Limits) -> Self {
        let authority = reqwest::Certificate::from_der(authority).unwrap();
        Self::made(limits, vec![authority], false).unwrap()
    }

    /// A client that trusts the list of the system only, as one of the builder, but reaches a
    /// server on 127.0.0.1. Only the tests of this crate see it.
    #[cfg(test)]
    pub(crate) fn of_the_system_reaching_inside() -> Self {
        Self::made(Limits::default(), Vec::new(), false).unwrap()
    }
}

/// Whether a try failed before anything was sent: no answer of DNS, the connection refused,
/// the greeting of TLS failed, or connecting ran out of its time. A name refused for pointing
/// inside a network would be refused again.
fn could_not_connect(error: &reqwest::Error) -> bool {
    error.is_connect() && !points_inside(error)
}

/// The address written in the request as such, e.g. `127.0.0.1` in `https://127.0.0.1/`, or
/// `::1` in `https://[::1]/`, rather than a name. The parsed address already writes other
/// spellings the usual way, e.g. `https://2130706433/` as `127.0.0.1`.
fn written_address(address: &Url) -> Option<IpAddr> {
    let host = address.host_str()?;
    let host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    host.parse().ok()
}
