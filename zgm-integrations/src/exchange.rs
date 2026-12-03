//! The exchange of a code for tokens at a provider, the refresh and the revocation of a token,
//! and how their answers are read.

use std::future::Future;
use std::time::Duration;

use serde_json::Value;

use crate::error::IntegrationsError;
use crate::http::{Http, HttpAnswer, HttpError};
use crate::provider::Provider;

/// How long the module waits for one answer of a provider, whatever the limits of the
/// application's [`Http`].
pub(crate) const REQUEST_TIME_LIMIT: Duration = Duration::from_secs(30);

/// What the exchange of a code sends.
pub(crate) struct Exchange<'a> {
    pub(crate) client_id: &'a str,
    pub(crate) client_secret: &'a str,
    pub(crate) redirect_uri: &'a str,
    pub(crate) code: &'a str,
    pub(crate) pkce_verifier: Option<&'a str>,
}

/// The tokens of a connection and what comes with them, as the provider gave them.
pub(crate) struct Tokens {
    pub(crate) access_token: String,
    /// `None` for a provider that gives none, e.g. Instagram.
    pub(crate) refresh_token: Option<String>,
    /// How long the access token lives, from the moment of the answer.
    pub(crate) expires_in: Duration,
    /// The scopes the person consented to, which may be fewer than were asked for.
    pub(crate) scopes: Vec<String>,
}

/// What the answer to the exchange of a code gives, before a token that lives an hour is
/// exchanged for one that lives longer.
struct FirstTokens {
    access_token: String,
    refresh_token: Option<String>,
    /// `None` when the answer has none and the token is exchanged again, e.g. Instagram's.
    expires_in: Option<Duration>,
    scopes: Vec<String>,
}

/// Exchanges a code for the tokens of a connection: a `POST` of a form to the provider's
/// address of tokens, and for a provider whose first token lives an hour, e.g. Instagram, a
/// `GET` that exchanges it at once for one that lives longer. Each request has
/// [`REQUEST_TIME_LIMIT`]; none is sent again.
pub(crate) async fn exchange_code(
    http: &dyn Http,
    provider: Provider,
    exchange: &Exchange<'_>,
) -> Result<Tokens, IntegrationsError> {
    let description = provider.description();
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", exchange.code),
        ("redirect_uri", exchange.redirect_uri),
        ("client_id", exchange.client_id),
        ("client_secret", exchange.client_secret),
    ];
    if let Some(verifier) = exchange.pkce_verifier {
        form.push(("code_verifier", verifier));
    }
    let answer = within_time_limit(http.post_form(description.token_url, &form)).await?;
    let body = successful(&answer)?;
    let first = match provider {
        Provider::Google => google_tokens(&body)?,
        Provider::Instagram => instagram_tokens(&body)?,
    };

    let Some(long_lived) = &description.long_lived else {
        return Ok(Tokens {
            access_token: first.access_token,
            refresh_token: first.refresh_token,
            expires_in: first
                .expires_in
                .ok_or(IntegrationsError::UnexpectedAnswer("expires_in"))?,
            scopes: first.scopes,
        });
    };
    let query = [
        ("grant_type", long_lived.grant_type),
        ("client_secret", exchange.client_secret),
        ("access_token", first.access_token.as_str()),
    ];
    let answer = within_time_limit(http.get(long_lived.url, &query)).await?;
    let body = successful(&answer)?;
    Ok(Tokens {
        access_token: text(&body, "access_token")?,
        refresh_token: first.refresh_token,
        expires_in: seconds(&body, "expires_in")?,
        scopes: first.scopes,
    })
}

/// What the refresh of an access token gives.
pub(crate) struct Refreshed {
    pub(crate) access_token: String,
    /// A new refresh token, when the provider gives one: the old one is then replaced, as RFC
    /// 6749 section 6 asks.
    pub(crate) refresh_token: Option<String>,
    /// How long the new access token lives, from the moment of the answer.
    pub(crate) expires_in: Duration,
}

/// Refreshes an access token with the refresh token, as RFC 6749 section 6 says: a `POST` of a
/// form to `url` with the `grant_type`, the refresh token, the client id and the client
/// secret, e.g. Google's. The request has [`REQUEST_TIME_LIMIT`] and is not sent again.
pub(crate) async fn refresh_with_refresh_token(
    http: &dyn Http,
    url: &str,
    grant_type: &str,
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<Refreshed, IntegrationsError> {
    let form = [
        ("grant_type", grant_type),
        ("refresh_token", refresh_token),
        ("client_id", client_id),
        ("client_secret", client_secret),
    ];
    let answer = within_time_limit(http.post_form(url, &form)).await?;
    refreshed(&successful(&answer)?)
}

/// Refreshes an access token with itself, before it runs out: a `GET` of `url` with the
/// `grant_type` and the token, e.g. Instagram's. The request has [`REQUEST_TIME_LIMIT`] and is
/// not sent again.
pub(crate) async fn refresh_access_token(
    http: &dyn Http,
    url: &str,
    grant_type: &str,
    access_token: &str,
) -> Result<Refreshed, IntegrationsError> {
    let query = [("grant_type", grant_type), ("access_token", access_token)];
    let answer = within_time_limit(http.get(url, &query)).await?;
    refreshed(&successful(&answer)?)
}

/// Revokes a token at `url` with a `POST` of a form with `token`, as RFC 7009 says, e.g. at
/// Google. Any answer of success is enough; its body is not read. The request has
/// [`REQUEST_TIME_LIMIT`] and is not sent again.
pub(crate) async fn revoke(
    http: &dyn Http,
    url: &str,
    token: &str,
) -> Result<(), IntegrationsError> {
    let answer = within_time_limit(http.post_form(url, &[("token", token)])).await?;
    if (200..300).contains(&answer.status) {
        Ok(())
    } else {
        Err(IntegrationsError::ProviderRefused {
            status: answer.status,
            error: reason(&answer.body),
        })
    }
}

/// Whether an error of a request to a provider is that no answer came, rather than a refusal:
/// none at all ([`IntegrationsError::Http`]), none in time ([`IntegrationsError::TimedOut`]),
/// or one that says to come back later, `429` or a `5xx` of a provider that failed. A refusal
/// with another status, e.g. `400` with `invalid_grant`, and an answer the module cannot read
/// are not.
pub(crate) fn no_answer(error: &IntegrationsError) -> bool {
    matches!(
        error,
        IntegrationsError::Http(_)
            | IntegrationsError::TimedOut
            | IntegrationsError::ProviderRefused {
                status: 429 | 500..=599,
                ..
            }
    )
}

/// The answer of a request, or [`IntegrationsError::TimedOut`] when none came within
/// [`REQUEST_TIME_LIMIT`].
async fn within_time_limit(
    request: impl Future<Output = Result<HttpAnswer, HttpError>>,
) -> Result<HttpAnswer, IntegrationsError> {
    let answer = tokio::time::timeout(REQUEST_TIME_LIMIT, request)
        .await
        .map_err(|_| IntegrationsError::TimedOut)?;
    Ok(answer?)
}

/// The body of an answer of success, read as JSON, or the refusal of the provider for an answer
/// with another status.
fn successful(answer: &HttpAnswer) -> Result<Value, IntegrationsError> {
    if !(200..300).contains(&answer.status) {
        return Err(IntegrationsError::ProviderRefused {
            status: answer.status,
            error: reason(&answer.body),
        });
    }
    serde_json::from_slice(&answer.body)
        .map_err(|_| IntegrationsError::UnexpectedAnswer("JSON body"))
}

/// The provider's short word for why it refused, from the three shapes the providers use:
/// `{"error":"invalid_grant"}` of OAuth (Google), `{"error":{"type":"OAuthException",…}}` of the
/// Graph API (Instagram's exchange for 60 days) and `{"error_type":"OAuthException",…}`
/// (Instagram's exchange of a code). `None` for any other body.
fn reason(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let word = match value.get("error") {
        Some(Value::String(word)) => word,
        Some(Value::Object(error)) => error.get("type")?.as_str()?,
        _ => value.get("error_type")?.as_str()?,
    };
    Some(word.to_owned())
}

/// Google's answer: `{"access_token":"ya29…","expires_in":3599,"refresh_token":"1//0g…",
/// "scope":"https://… https://…","token_type":"Bearer"}`, its scopes joined with a space. A
/// refresh token is required: without it the connection would stop working after an hour.
fn google_tokens(body: &Value) -> Result<FirstTokens, IntegrationsError> {
    let scope = body
        .get("scope")
        .and_then(Value::as_str)
        .ok_or(IntegrationsError::UnexpectedAnswer("scope"))?;
    Ok(FirstTokens {
        access_token: text(body, "access_token")?,
        refresh_token: Some(text(body, "refresh_token")?),
        expires_in: Some(seconds(body, "expires_in")?),
        scopes: split(scope, ' '),
    })
}

/// Instagram's answer, as its documentation shows it:
/// `{"data":[{"access_token":"IGQ…","user_id":"1020…","permissions":"instagram_business_basic,…"}]}`;
/// a flat object without `data`, and the permissions as a list, are read too, as no real answer
/// was seen. The id of the person at Instagram is not read: it would say whose the connection
/// is.
fn instagram_tokens(body: &Value) -> Result<FirstTokens, IntegrationsError> {
    let answer = match body.get("data") {
        Some(Value::Array(items)) => items
            .first()
            .ok_or(IntegrationsError::UnexpectedAnswer("access_token"))?,
        _ => body,
    };
    let scopes = match answer.get("permissions") {
        Some(Value::String(joined)) => split(joined, ','),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or(IntegrationsError::UnexpectedAnswer("permissions"))?,
        _ => return Err(IntegrationsError::UnexpectedAnswer("permissions")),
    };
    Ok(FirstTokens {
        access_token: text(answer, "access_token")?,
        refresh_token: None,
        expires_in: None,
        scopes,
    })
}

/// The answer to a refresh: Google's `{"access_token":"ya29…","expires_in":3599,"scope":"…",
/// "token_type":"Bearer"}` and Instagram's `{"access_token":"IGQ…","token_type":"bearer",
/// "expires_in":5183944}`. A `refresh_token` in it is taken too; the scopes are not read, as a
/// refresh does not change them.
fn refreshed(body: &Value) -> Result<Refreshed, IntegrationsError> {
    Ok(Refreshed {
        access_token: text(body, "access_token")?,
        refresh_token: text(body, "refresh_token").ok(),
        expires_in: seconds(body, "expires_in")?,
    })
}

/// A text field of an answer that is not empty, or [`IntegrationsError::UnexpectedAnswer`]
/// naming it.
fn text(body: &Value, name: &'static str) -> Result<String, IntegrationsError> {
    body.get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or(IntegrationsError::UnexpectedAnswer(name))
}

/// A field of an answer with a whole number of seconds, e.g. `"expires_in":3599`.
fn seconds(body: &Value, name: &'static str) -> Result<Duration, IntegrationsError> {
    body.get(name)
        .and_then(Value::as_u64)
        .map(Duration::from_secs)
        .ok_or(IntegrationsError::UnexpectedAnswer(name))
}

/// The scopes of a text joined with a separator, without the empty ones and the spaces around.
fn split(joined: &str, separator: char) -> Vec<String> {
    joined
        .split(separator)
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use serde_json::json;

    use super::*;

    /// A provider that never answers.
    struct Silent;

    #[async_trait]
    impl Http for Silent {
        async fn post_form(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
            std::future::pending().await
        }

        async fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
            std::future::pending().await
        }
    }

    const EXCHANGE: Exchange<'static> = Exchange {
        client_id: "123-abc.apps.googleusercontent.com",
        client_secret: "s3cr3t",
        redirect_uri: "https://leads.run/back/google",
        code: "4/0Ab",
        pkce_verifier: None,
    };

    #[tokio::test(start_paused = true)]
    async fn a_provider_that_does_not_answer_in_30_seconds_is_timed_out() {
        let started = tokio::time::Instant::now();

        let error = exchange_code(&Silent, Provider::Google, &EXCHANGE)
            .await
            .err()
            .unwrap();

        assert!(matches!(error, IntegrationsError::TimedOut), "{error}");
        assert_eq!(started.elapsed(), Duration::from_secs(30));
    }

    #[test]
    fn the_answer_of_google_gives_its_tokens_and_the_scopes_joined_with_a_space() {
        let answer = json!({
            "access_token": "ya29.a0",
            "expires_in": 3599,
            "refresh_token": "1//0g",
            "scope": "https://www.googleapis.com/auth/drive.file openid",
            "token_type": "Bearer",
            "id_token": "eyJ"
        });

        let tokens = google_tokens(&answer).unwrap();

        assert_eq!(tokens.access_token, "ya29.a0");
        assert_eq!(tokens.refresh_token.as_deref(), Some("1//0g"));
        assert_eq!(tokens.expires_in, Some(Duration::from_secs(3599)));
        assert_eq!(
            tokens.scopes,
            ["https://www.googleapis.com/auth/drive.file", "openid"]
        );
    }

    #[test]
    fn an_answer_of_google_without_a_field_it_needs_names_the_field() {
        let whole = json!({
            "access_token": "ya29.a0",
            "expires_in": 3599,
            "refresh_token": "1//0g",
            "scope": "openid"
        });
        for field in ["access_token", "expires_in", "refresh_token", "scope"] {
            let mut answer = whole.clone();
            answer.as_object_mut().unwrap().remove(field);

            let error = google_tokens(&answer).err().unwrap();

            assert!(
                matches!(error, IntegrationsError::UnexpectedAnswer(name) if name == field),
                "{error}"
            );
        }
        let mut empty_token = whole.clone();
        empty_token["access_token"] = json!("");
        assert!(matches!(
            google_tokens(&empty_token).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("access_token")
        ));
    }

    #[test]
    fn the_answer_of_instagram_is_read_as_its_documentation_shows_it_and_flat() {
        let documented = json!({"data": [{
            "access_token": "IGQshort",
            "user_id": "1020",
            "permissions": "instagram_business_basic,instagram_business_content_publish"
        }]});
        let flat = json!({
            "access_token": "IGQshort",
            "user_id": 1020,
            "permissions": ["instagram_business_basic", "instagram_business_content_publish"]
        });

        for answer in [documented, flat] {
            let tokens = instagram_tokens(&answer).unwrap();

            assert_eq!(tokens.access_token, "IGQshort");
            assert_eq!(tokens.refresh_token, None);
            assert_eq!(tokens.expires_in, None);
            assert_eq!(
                tokens.scopes,
                [
                    "instagram_business_basic",
                    "instagram_business_content_publish"
                ]
            );
        }
    }

    #[test]
    fn an_answer_of_instagram_without_a_token_or_permissions_names_what_is_missing() {
        let no_token = json!({"data": [{"permissions": "instagram_business_basic"}]});
        let no_permissions = json!({"data": [{"access_token": "IGQshort"}]});
        let empty_data = json!({"data": []});

        assert!(matches!(
            instagram_tokens(&no_token).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("access_token")
        ));
        assert!(matches!(
            instagram_tokens(&no_permissions).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("permissions")
        ));
        assert!(matches!(
            instagram_tokens(&empty_data).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("access_token")
        ));
    }

    #[test]
    fn the_reason_of_a_refusal_is_read_from_each_shape_of_the_providers() {
        let google = br#"{"error":"invalid_grant","error_description":"Bad Request"}"#;
        let graph = br#"{"error":{"message":"Invalid OAuth access token","type":"OAuthException","code":190}}"#;
        let instagram = br#"{"error_type":"OAuthException","code":400,"error_message":"Matching code was not found or was already used"}"#;

        assert_eq!(reason(google).as_deref(), Some("invalid_grant"));
        assert_eq!(reason(graph).as_deref(), Some("OAuthException"));
        assert_eq!(reason(instagram).as_deref(), Some("OAuthException"));
        assert_eq!(reason(b"<html>502 Bad Gateway</html>"), None);
        assert_eq!(reason(br#"{"message":"no"}"#), None);
    }

    #[test]
    fn the_answer_of_a_refresh_gives_the_token_and_its_time_and_a_new_refresh_token_if_any() {
        let google = json!({
            "access_token": "ya29.new",
            "expires_in": 3599,
            "scope": "https://www.googleapis.com/auth/drive.file",
            "token_type": "Bearer"
        });
        let google_with_a_new_refresh_token = json!({
            "access_token": "ya29.new",
            "expires_in": 3599,
            "refresh_token": "1//0new"
        });
        let instagram = json!({
            "access_token": "IGQnew",
            "token_type": "bearer",
            "expires_in": 5183944
        });

        let google = refreshed(&google).unwrap();
        let google_with_a_new_refresh_token = refreshed(&google_with_a_new_refresh_token).unwrap();
        let instagram = refreshed(&instagram).unwrap();

        assert_eq!(google.access_token, "ya29.new");
        assert_eq!(google.refresh_token, None);
        assert_eq!(google.expires_in, Duration::from_secs(3599));
        assert_eq!(
            google_with_a_new_refresh_token.refresh_token.as_deref(),
            Some("1//0new")
        );
        assert_eq!(instagram.access_token, "IGQnew");
        assert_eq!(instagram.refresh_token, None);
        assert_eq!(instagram.expires_in, Duration::from_secs(5183944));
    }

    #[test]
    fn an_answer_of_a_refresh_without_the_token_or_its_time_names_what_is_missing() {
        let no_token = json!({"expires_in": 3599});
        let no_time = json!({"access_token": "ya29.new"});
        let empty_refresh_token =
            json!({"access_token": "ya29.new", "expires_in": 3599, "refresh_token": ""});

        assert!(matches!(
            refreshed(&no_token).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("access_token")
        ));
        assert!(matches!(
            refreshed(&no_time).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("expires_in")
        ));
        assert_eq!(refreshed(&empty_refresh_token).unwrap().refresh_token, None);
    }

    #[test]
    fn no_answer_is_none_at_all_none_in_time_429_or_a_5xx_and_not_a_refusal() {
        let refused = |status| IntegrationsError::ProviderRefused {
            status,
            error: None,
        };

        assert!(no_answer(&IntegrationsError::Http(HttpError::new(
            "refused"
        ))));
        assert!(no_answer(&IntegrationsError::TimedOut));
        for status in [429, 500, 502, 503, 599] {
            assert!(no_answer(&refused(status)), "{status}");
        }
        for status in [400, 401, 403, 404, 428, 430, 499, 600] {
            assert!(!no_answer(&refused(status)), "{status}");
        }
        assert!(!no_answer(&IntegrationsError::UnexpectedAnswer(
            "expires_in"
        )));
        assert!(!no_answer(&IntegrationsError::NoSuchAuthorization));
    }

    /// A provider that gives one answer to every request.
    struct Answering(u16, &'static str);

    #[async_trait]
    impl Http for Answering {
        async fn post_form(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
            Ok(HttpAnswer {
                status: self.0,
                body: self.1.as_bytes().to_vec(),
            })
        }

        async fn get(&self, _: &str, _: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
            unreachable!("a revocation is a POST")
        }
    }

    #[tokio::test]
    async fn a_revocation_is_done_on_any_answer_of_success_and_refused_on_another() {
        const URL: &str = "https://oauth2.googleapis.com/revoke";

        revoke(&Answering(200, ""), URL, "1//0g").await.unwrap();
        revoke(&Answering(200, "<html>"), URL, "1//0g")
            .await
            .unwrap();
        let refused = revoke(
            &Answering(400, r#"{"error":"invalid_token"}"#),
            URL,
            "1//0g",
        )
        .await
        .err()
        .unwrap();
        let failed = revoke(&Answering(503, ""), URL, "1//0g")
            .await
            .err()
            .unwrap();

        assert!(
            matches!(
                &refused,
                IntegrationsError::ProviderRefused { status: 400, error: Some(word) }
                    if word == "invalid_token"
            ),
            "{refused}"
        );
        assert!(!no_answer(&refused));
        assert!(no_answer(&failed), "{failed}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_revocation_without_an_answer_in_30_seconds_is_timed_out() {
        let error = revoke(&Silent, "https://oauth2.googleapis.com/revoke", "1//0g")
            .await
            .err()
            .unwrap();

        assert!(matches!(error, IntegrationsError::TimedOut), "{error}");
    }

    #[test]
    fn an_answer_of_success_that_is_not_json_is_unexpected() {
        let answer = HttpAnswer {
            status: 200,
            body: b"<html>".to_vec(),
        };

        assert!(matches!(
            successful(&answer).err().unwrap(),
            IntegrationsError::UnexpectedAnswer("JSON body")
        ));
    }
}
