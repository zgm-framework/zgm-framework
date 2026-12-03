//! A valid access token of a connection.

use std::fmt;

/// An access token of a connection, valid when it is given, e.g. `ya29…` for Anna's Google
/// Drive, as [`IntegrationScope::access_token`](crate::IntegrationScope::access_token) gives
/// it. The application sends it to the provider's API itself, e.g. in the header
/// `Authorization: Bearer ya29…`.
///
/// Its `Debug` does not show it, so that a log of the application does not hold it.
#[derive(Clone)]
pub struct AccessToken(String);

impl AccessToken {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    /// The token, e.g. `ya29…`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The token, as a text of its own.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AccessToken(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_of_a_token_does_not_show_it() {
        let token = AccessToken::new("ya29.a0-secret".to_owned());

        assert_eq!(format!("{token:?}"), "AccessToken(…)");
        assert_eq!(token.as_str(), "ya29.a0-secret");
        assert_eq!(token.into_string(), "ya29.a0-secret");
    }
}
