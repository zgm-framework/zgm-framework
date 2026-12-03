//! `zgm-http-client`: an HTTP client over `reqwest` with its protections always on.
//!
//! [`HttpClient::builder`] makes a client. [`HttpClient::post_form`] sends a form, e.g. a
//! `code` to the address where Google exchanges it for tokens, and [`HttpClient::get`] a
//! request with its fields in the address, e.g. Instagram's exchange of a token for one of 60
//! days; both give back the [`Response`], whatever its status, unless the caller named that
//! status an error, and send it again if it asks for it with [`Retry`].
//!
//! What cannot be turned off:
//!
//! - **HTTPS only,** with the certificate of the server checked against the list of
//!   authorities of the system.
//! - **No redirect is followed:** a `302` is an answer like any other, so a form with a
//!   `client_secret` in it is never sent on to another address.
//! - **Limits of time,** for connecting and for the whole request; they can be changed, not
//!   removed.
//! - **A limit of the size of an answer,** 1 MiB unless the builder is given another: the
//!   client reads no more, so a broken or a hostile server cannot fill its memory. It asks for
//!   no packed answer, so it counts the very bytes that come.
//! - **No address inside a network,** e.g. `127.0.0.1`, `10.0.0.5` or `169.254.169.254`,
//!   where a server in a cloud keeps its keys: neither written in the request nor one its
//!   name points to.
//! - **No proxy of the system:** a variable such as `HTTPS_PROXY` does not send the requests
//!   through another server.
//! - **Errors without the address:** an address may hold a secret, e.g. Instagram's
//!   `access_token`, so no error of the client says it.
//! - **A request is sent once,** unless it asks for tries more with [`Retry`], and then sent
//!   again only when the server surely did not do it.

mod client;
mod error;
mod inside;
mod response;
mod retry;

#[cfg(test)]
mod tests;

pub use client::HttpClient;
pub use error::HttpClientError;
pub use response::Response;
pub use retry::Retry;
