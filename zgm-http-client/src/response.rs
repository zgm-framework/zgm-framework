//! What a server answered.

use std::fmt;

/// The answer of a server: its status and its body, read whole.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    status: u16,
    body: Vec<u8>,
}

impl Response {
    pub(crate) fn new(status: u16, body: Vec<u8>) -> Self {
        Self { status, body }
    }

    /// The status, e.g. `200`, or `400` when Google refuses a `code` that has expired.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The body, e.g. `{"access_token":"ya29…","expires_in":3599,…}`.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// The body, taken out of the answer.
    pub fn into_body(self) -> Vec<u8> {
        self.body
    }
}

/// Shows the status and the length of the body, not the body: it may hold a token, and what is
/// printed with `{:?}` tends to end up in a log.
impl fmt::Debug for Response {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Response")
            .field("status", &self.status)
            .field("body_length", &self.body.len())
            .finish()
    }
}
