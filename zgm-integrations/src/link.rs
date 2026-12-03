//! The link to the consent screen of a provider, and the random values it carries.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use crate::error::IntegrationsError;
use crate::provider::Description;

/// How many random bytes a state or a PKCE verifier is made of: 256 bits, written as 43
/// characters, the length RFC 7636 recommends for a verifier.
const RANDOM_BYTES: usize = 32;

/// A value nobody can guess, as text a link can carry: 32 bytes from the randomness of the
/// operating system, in the URL-safe alphabet of base64 without padding (`A–Z a–z 0–9 - _`),
/// which is also the alphabet of a PKCE verifier.
pub(crate) fn random_text() -> Result<String, IntegrationsError> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| IntegrationsError::NoRandomness)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The PKCE challenge of a verifier by the method `S256`: the SHA-256 of its text, in the same
/// alphabet (RFC 7636, section 4.2).
pub(crate) fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// What goes into a link, besides what the provider itself needs.
pub(crate) struct Link<'a> {
    pub(crate) client_id: &'a str,
    pub(crate) redirect_uri: &'a str,
    pub(crate) scopes: &'a [String],
    pub(crate) state: &'a str,
    pub(crate) pkce_verifier: Option<&'a str>,
}

/// The link to the consent screen of a provider: its address with the parameters of OAuth,
/// the PKCE challenge when there is a verifier, and the parameters the provider needs beyond
/// those, each encoded as a query of a URL.
pub(crate) fn consent_link(provider: &Description, link: &Link<'_>) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("client_id", link.client_id)
        .append_pair("redirect_uri", link.redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &link.scopes.join(provider.scope_separator))
        .append_pair("state", link.state);
    if let Some(verifier) = link.pkce_verifier {
        query
            .append_pair("code_challenge", &challenge(verifier))
            .append_pair("code_challenge_method", "S256");
    }
    for (name, value) in provider.extra_parameters {
        query.append_pair(name, value);
    }
    format!("{}?{}", provider.authorize_url, query.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_of_the_verifier_of_rfc_7636_is_the_one_it_gives() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn a_random_text_is_43_characters_of_the_url_safe_alphabet_and_never_the_same() {
        let first = random_text().unwrap();
        let second = random_text().unwrap();

        assert_eq!(first.len(), 43);
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "{first}"
        );
        assert_ne!(first, second);
    }
}
