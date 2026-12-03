//! The providers the module connects with, and what it knows of each.

use std::time::Duration;

/// A provider the module knows how to connect with. The list is closed: the module needs the
/// addresses and the quirks of every provider, e.g. that Instagram gives no refresh token, so a
/// provider it does not know could not be used, and a new one comes with a new version of the
/// module. `#[non_exhaustive]`, so that a new one does not break a `match` of the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Provider {
    /// Google, e.g. for Google Drive.
    Google,
    /// Instagram, through the Instagram API with Instagram Login, for professional accounts.
    Instagram,
}

/// What the module knows of a provider: what the link to its consent screen, the exchange of a
/// code, the refresh of a token and the end of a connection need. How the answers of each are
/// read is in `exchange`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Description {
    /// The address of the consent screen, to which the link sends a person.
    pub(crate) authorize_url: &'static str,
    /// The address a code is exchanged at for tokens, with a `POST` of a form.
    pub(crate) token_url: &'static str,
    /// For a provider whose first token lives an hour, e.g. Instagram, how it is exchanged at
    /// once for one that lives longer.
    pub(crate) long_lived: Option<LongLived>,
    /// What the scopes are joined with in the link.
    pub(crate) scope_separator: &'static str,
    /// The parameters of the link the provider needs beyond those of OAuth.
    pub(crate) extra_parameters: &'static [(&'static str, &'static str)],
    /// Whether the link carries a PKCE challenge.
    pub(crate) pkce: bool,
    /// How an access token is refreshed.
    pub(crate) refresh: Refresh,
    /// How long before an access token runs out it is refreshed: a call for a token with less
    /// time left refreshes it first.
    pub(crate) refresh_margin: Duration,
    /// When the loop of background jobs refreshes a token nobody asks for, so that the
    /// connection does not die unused.
    pub(crate) kept_alive: KeptAlive,
    /// The address a refresh token is revoked at when its connection ends, with a `POST` of a
    /// form with `token`; `None` for a provider that offers none, e.g. Instagram.
    pub(crate) revoke_url: Option<&'static str>,
}

/// When the loop of background jobs refreshes the token of a connection: while the time since
/// its access token ran out is at least `from_seconds` and less than `until_seconds`, below
/// zero before it runs out. Outside it, the loop leaves the connection: too early, or too late
/// to save.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct KeptAlive {
    pub(crate) from_seconds: i64,
    pub(crate) until_seconds: i64,
}

const DAY_SECONDS: i64 = 24 * 60 * 60;

/// How a provider refreshes an access token.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// With the refresh token, as RFC 6749 section 6 says: a `POST` of a form to `url` with the
    /// `grant_type`, the refresh token, the client id and the client secret, e.g. Google's.
    WithRefreshToken {
        url: &'static str,
        grant_type: &'static str,
    },
    /// With the access token itself, before it runs out: a `GET` of `url` with the
    /// `grant_type` and the token, e.g. Instagram's, which gives no refresh token.
    WithAccessToken {
        url: &'static str,
        grant_type: &'static str,
    },
}

/// The exchange of a token for one that lives longer: a `GET` of the address with the
/// `grant_type`, the client secret and the token.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LongLived {
    /// The address of the exchange.
    pub(crate) url: &'static str,
    /// The `grant_type` the provider asks for.
    pub(crate) grant_type: &'static str,
}

/// Google: scopes joined with a space, as OAuth says. A refresh token comes only with
/// `access_type=offline`, and only on a consent screen, so `prompt=consent` shows one also to
/// a person who consented before, e.g. one who connects again after disconnecting. Its access
/// token lives an hour and is refreshed with the refresh token when it has less than five
/// minutes left, so that the application always gets one that works for five more. A refresh
/// token unused for six months stops working, so the loop refreshes a connection unused for five
/// months, until six.
const GOOGLE: Description = Description {
    authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
    token_url: "https://oauth2.googleapis.com/token",
    long_lived: None,
    scope_separator: " ",
    extra_parameters: &[("access_type", "offline"), ("prompt", "consent")],
    pkce: true,
    refresh: Refresh::WithRefreshToken {
        url: "https://oauth2.googleapis.com/token",
        grant_type: "refresh_token",
    },
    refresh_margin: Duration::from_mins(5),
    kept_alive: KeptAlive {
        from_seconds: 150 * DAY_SECONDS,
        until_seconds: 180 * DAY_SECONDS,
    },
    revoke_url: Some("https://oauth2.googleapis.com/revoke"),
};

/// Instagram, through the Instagram API with Instagram Login: scopes joined with a comma, as in
/// its examples, and no PKCE, which its documentation names neither in the link nor in the
/// exchange of the code. The code gives a token of an hour, exchanged at once for one of 60
/// days. That one is refreshed with itself when it has less than 30 days left, so at most once
/// a month; Instagram refreshes only a token at least 24 hours old. The loop refreshes one
/// nobody asks for in its last 30 days; once it has run out, Instagram refreshes it no more.
/// Its documentation offers no way for an application to revoke a token.
const INSTAGRAM: Description = Description {
    authorize_url: "https://www.instagram.com/oauth/authorize",
    token_url: "https://api.instagram.com/oauth/access_token",
    long_lived: Some(LongLived {
        url: "https://graph.instagram.com/access_token",
        grant_type: "ig_exchange_token",
    }),
    scope_separator: ",",
    extra_parameters: &[],
    pkce: false,
    refresh: Refresh::WithAccessToken {
        url: "https://graph.instagram.com/refresh_access_token",
        grant_type: "ig_refresh_token",
    },
    refresh_margin: Duration::from_hours(30 * 24),
    kept_alive: KeptAlive {
        from_seconds: -30 * DAY_SECONDS,
        until_seconds: 0,
    },
    revoke_url: None,
};

impl Provider {
    /// Every provider the module knows, in the order the loop of background jobs goes through
    /// them.
    pub(crate) const ALL: [Provider; 2] = [Self::Google, Self::Instagram];

    /// The word the tables keep, e.g. `google`. Only the module writes it, so the database does
    /// not check it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Instagram => "instagram",
        }
    }

    /// The provider of a word the tables keep, or `None` for a word the module does not know.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_str() == word)
    }

    /// What the module knows of the provider.
    pub(crate) fn description(self) -> &'static Description {
        match self {
            Self::Google => &GOOGLE,
            Self::Instagram => &INSTAGRAM,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_asks_for_a_refresh_token_on_a_consent_screen_with_pkce_and_refreshes_with_it() {
        let google = Provider::Google.description();

        assert_eq!(
            google.authorize_url,
            "https://accounts.google.com/o/oauth2/v2/auth"
        );
        assert_eq!(google.token_url, "https://oauth2.googleapis.com/token");
        assert_eq!(google.long_lived, None);
        assert_eq!(google.scope_separator, " ");
        assert_eq!(
            google.extra_parameters,
            [("access_type", "offline"), ("prompt", "consent")]
        );
        assert!(google.pkce);
        assert_eq!(
            google.refresh,
            Refresh::WithRefreshToken {
                url: "https://oauth2.googleapis.com/token",
                grant_type: "refresh_token",
            }
        );
        assert_eq!(google.refresh_margin, Duration::from_secs(5 * 60));
        assert_eq!(
            google.kept_alive,
            KeptAlive {
                from_seconds: 150 * 86_400,
                until_seconds: 180 * 86_400,
            }
        );
        assert_eq!(
            google.revoke_url,
            Some("https://oauth2.googleapis.com/revoke")
        );
    }

    #[test]
    fn every_provider_is_read_back_from_its_word_and_no_other_word_is_one() {
        assert_eq!(Provider::from_word("google"), Some(Provider::Google));
        assert_eq!(Provider::from_word("instagram"), Some(Provider::Instagram));
        assert_eq!(Provider::from_word("Google"), None);
        assert_eq!(Provider::from_word("myspace"), None);
    }

    #[test]
    fn instagram_joins_scopes_with_a_comma_has_no_pkce_and_a_token_of_60_days_refreshed_monthly() {
        let instagram = Provider::Instagram.description();

        assert_eq!(
            instagram.authorize_url,
            "https://www.instagram.com/oauth/authorize"
        );
        assert_eq!(
            instagram.token_url,
            "https://api.instagram.com/oauth/access_token"
        );
        assert_eq!(
            instagram.long_lived,
            Some(LongLived {
                url: "https://graph.instagram.com/access_token",
                grant_type: "ig_exchange_token",
            })
        );
        assert_eq!(instagram.scope_separator, ",");
        assert!(instagram.extra_parameters.is_empty());
        assert!(!instagram.pkce);
        assert_eq!(
            instagram.refresh,
            Refresh::WithAccessToken {
                url: "https://graph.instagram.com/refresh_access_token",
                grant_type: "ig_refresh_token",
            }
        );
        assert_eq!(
            instagram.refresh_margin,
            Duration::from_secs(30 * 24 * 60 * 60)
        );
        assert_eq!(
            instagram.kept_alive,
            KeptAlive {
                from_seconds: -30 * 86_400,
                until_seconds: 0,
            }
        );
        assert_eq!(instagram.revoke_url, None);
    }
}
