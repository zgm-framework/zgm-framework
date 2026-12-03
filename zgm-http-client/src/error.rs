//! What can go wrong in the client.
//!
//! No error holds the address of the request, nor shows the body of an answer: either may hold
//! a secret, and an error tends to end up in a log.

use crate::inside::PointsInside;
use crate::response::Response;

/// An error of the client.
#[derive(Debug, thiserror::Error)]
pub enum HttpClientError {
    /// The client could not be made, e.g. the list of authorities of the system could not be
    /// read.
    #[error("the client could not be made: {0}")]
    Setup(#[source] reqwest::Error),

    /// The text given as the address is not an address; nothing is sent.
    #[error("the address of the request is not an address")]
    NotAnAddress,

    /// The address is not one of HTTPS, e.g. `http://…`; nothing is sent.
    #[error("the address of the request is not one of HTTPS")]
    NotHttps,

    /// The address is inside a network rather than in the internet, e.g. `https://127.0.0.1`
    /// or `https://10.0.0.5`, or its name points to one such address among others; nothing is
    /// sent. There is no way to allow one.
    #[error("the address of the request, or one its name points to, is inside a network")]
    InsideAddress,

    /// No whole answer came within a limit of time: connecting took longer than its limit, or
    /// the whole request longer than its own. The server may have received the request.
    #[error("no answer came within the limit of time")]
    TimedOut,

    /// No answer came, for another reason than the time: e.g. nothing listens at the address,
    /// the certificate of the server is not one the client trusts, or the connection broke.
    #[error("the request failed: {0}")]
    Failed(#[source] reqwest::Error),

    /// The answer is longer than the client reads, `max_answer_size` of
    /// [`HttpClient::builder`](crate::HttpClient::builder): the server said so beforehand, in
    /// its `Content-Length`, or it came out while reading. Nothing of the body is kept, and the
    /// connection is closed.
    #[error("the answer, of the status {status}, is longer than {limit} bytes")]
    TooBig {
        /// The status of the answer, e.g. `200`.
        status: u16,
        /// The limit of the client, in bytes.
        limit: u64,
    },

    /// The server answered with a status the caller named an error, with `error_statuses` of
    /// [`post_form`](crate::HttpClient::post_form) or [`get`](crate::HttpClient::get), e.g.
    /// `400`; the answer is here, so what the server wrote is not lost.
    #[error("the server answered with the status {}", .0.status())]
    Status(Response),
}

impl HttpClientError {
    /// The error of `reqwest` for a request that got no answer, without the address in it.
    pub(crate) fn of_request(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::TimedOut
        } else if points_inside(&error) {
            Self::InsideAddress
        } else {
            Self::Failed(error.without_url())
        }
    }
}

/// Whether the resolver refused the name of the request.
pub(crate) fn points_inside(error: &reqwest::Error) -> bool {
    let mut source = std::error::Error::source(error);
    while let Some(error) = source {
        if error.is::<PointsInside>() {
            return true;
        }
        source = error.source();
    }
    false
}
