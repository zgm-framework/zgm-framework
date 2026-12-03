//! `HttpClient::post_form` against the servers of `server`.

use std::error::Error;
use std::time::{Duration, Instant};

use super::server::{Answer, Authority, Listener, Server};
use crate::client::Limits;
use crate::{HttpClient, HttpClientError};

/// The form of Google's exchange of a `code`, as `finish` of `zgm-integrations` will send it.
pub(super) const FORM: [(&str, &str); 3] = [
    ("code", "4/0AbCdEf"),
    ("grant_type", "authorization_code"),
    ("redirect_uri", "https://leads.run/integrations/back"),
];

/// A client that trusts the test authority, with the limits a client has by default.
pub(super) fn client_of(authority: &Authority) -> HttpClient {
    HttpClient::trusting(authority.certificate(), Limits::default())
}

/// Everything an error says: its text, its `Debug` and those of its sources.
pub(super) fn everything_said_by(error: &HttpClientError) -> String {
    let mut said = format!("{error} {error:?}");
    let mut source = error.source();
    while let Some(error) = source {
        said.push_str(&format!(" {error} {error:?}"));
        source = error.source();
    }
    said
}

#[tokio::test]
async fn a_form_is_sent_with_post_as_a_form_with_its_fields_in_their_order() {
    let authority = Authority::new();
    let google = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;

    client_of(&authority)
        .post_form(&google.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap();

    let requests = google.requests();
    assert_eq!(requests.len(), 1);
    let (head, body) = requests[0].split_once("\r\n\r\n").unwrap();
    let head = head.to_lowercase();
    assert!(head.starts_with("post /token http/1.1\r\n"), "{head}");
    assert!(
        head.contains("\r\ncontent-type: application/x-www-form-urlencoded\r\n"),
        "{head}"
    );
    // It asks for no packed answer, so the limit of its size counts the bytes that come.
    assert!(!head.contains("accept-encoding"), "{head}");
    assert!(
        head.contains(concat!(
            "\r\nuser-agent: zgm-http-client/",
            env!("CARGO_PKG_VERSION")
        )),
        "{head}"
    );
    assert_eq!(
        body,
        "code=4%2F0AbCdEf&grant_type=authorization_code\
         &redirect_uri=https%3A%2F%2Fleads.run%2Fintegrations%2Fback"
    );
}

#[tokio::test]
async fn the_answer_is_given_back_with_its_status_and_its_body() {
    let authority = Authority::new();
    let tokens = r#"{"access_token":"ya29.a0Af","expires_in":3599,"refresh_token":"1//0g"}"#;
    let google = Server::start(
        &authority,
        Answer::of("200 OK", &["Content-Type: application/json"], tokens),
    )
    .await;

    let answer = client_of(&authority)
        .post_form(&google.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap();

    assert_eq!(answer.status(), 200);
    assert_eq!(answer.body(), tokens.as_bytes());
    // `Debug` does not show the body, which holds the tokens.
    assert_eq!(
        format!("{answer:?}"),
        format!("Response {{ status: 200, body_length: {} }}", tokens.len())
    );
}

#[tokio::test]
async fn an_answer_of_400_is_an_answer_and_not_an_error() {
    let authority = Authority::new();
    let refused = r#"{"error":"invalid_grant"}"#;
    let google = Server::start(&authority, Answer::of("400 Bad Request", &[], refused)).await;

    let answer = client_of(&authority)
        .post_form(&google.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap();

    assert_eq!(answer.status(), 400);
    assert_eq!(answer.body(), refused.as_bytes());
}

#[tokio::test]
async fn a_status_named_an_error_gives_the_error_with_the_answer_in_it() {
    let authority = Authority::new();
    let refused = r#"{"error":"invalid_grant"}"#;
    let google = Server::start(&authority, Answer::of("400 Bad Request", &[], refused)).await;

    let error = client_of(&authority)
        .post_form(&google.address("/token"))
        .form(FORM)
        .error_statuses(400..=599)
        .call()
        .await
        .unwrap_err();

    let HttpClientError::Status(answer) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(answer.status(), 400);
    assert_eq!(answer.body(), refused.as_bytes());
    assert_eq!(error.to_string(), "the server answered with the status 400");
}

#[tokio::test]
async fn a_status_not_named_an_error_is_an_answer() {
    let authority = Authority::new();
    let google = Server::start(&authority, Answer::of("400 Bad Request", &[], "{}")).await;
    let ok = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    let client = client_of(&authority);

    // Only those three are errors, so a 400 is an answer.
    let answer = client
        .post_form(&google.address("/token"))
        .form(FORM)
        .error_statuses([500, 502, 503])
        .call()
        .await
        .unwrap();
    assert_eq!(answer.status(), 400);

    let answer = client
        .post_form(&ok.address("/token"))
        .form(FORM)
        .error_statuses(400..=599)
        .call()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
}

#[tokio::test]
async fn a_redirect_is_an_answer_and_is_not_followed() {
    let authority = Authority::new();
    let elsewhere = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    let location = format!("Location: {}", elsewhere.address("/steal"));
    let google = Server::start(
        &authority,
        // 307 is the redirect that would send the form, `client_secret` and all, again.
        Answer::of("307 Temporary Redirect", &[&location], ""),
    )
    .await;

    let answer = client_of(&authority)
        .post_form(&google.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap();

    assert_eq!(answer.status(), 307);
    assert_eq!(elsewhere.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn an_address_of_http_is_refused_and_nothing_is_sent() {
    let authority = Authority::new();
    let listener = Listener::start().await;

    let error = client_of(&authority)
        .post_form(&listener.address("http", "/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::NotHttps), "{error:?}");
    assert_eq!(listener.connections(), 0);
}

#[tokio::test]
async fn a_text_that_is_not_an_address_is_refused() {
    let authority = Authority::new();

    let error = client_of(&authority)
        .post_form("oauth2.googleapis.com/token")
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::NotAnAddress), "{error:?}");
}

#[tokio::test]
async fn a_certificate_of_an_authority_the_system_does_not_know_is_refused() {
    let authority = Authority::new();
    let impostor = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    // Only the list of the system, which does not know the test authority.
    let client = HttpClient::of_the_system_reaching_inside();

    let error = client
        .post_form(&impostor.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::Failed(_)), "{error:?}");
    // Refused for the certificate, not for another reason.
    let said = everything_said_by(&error);
    assert!(said.contains("UnknownIssuer"), "{said}");
    assert_eq!(impostor.requests(), Vec::<String>::new());
}

#[tokio::test]
async fn no_error_says_the_address() {
    let authority = Authority::new();
    let impostor = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    let listener = Listener::start().await;
    let client = HttpClient::of_the_system_reaching_inside();
    let refusing_inside = HttpClient::builder().build().unwrap();

    // As Instagram's exchange for a token of 60 days puts its secret in the address.
    let query = "/access_token?client_secret=s3cr3t";
    let error = refusing_inside
        .post_form(&listener.address("https", query))
        .form(FORM)
        .call()
        .await
        .unwrap_err();
    assert!(matches!(error, HttpClientError::InsideAddress), "{error:?}");
    let said = everything_said_by(&error);
    assert!(!said.contains("s3cr3t"), "{said}");

    let addresses = [
        impostor.address(query),
        listener.address("http", query),
        format!("https//{query}"),
    ];
    for address in addresses {
        let error = client
            .post_form(&address)
            .form(FORM)
            .call()
            .await
            .unwrap_err();
        let said = everything_said_by(&error);
        assert!(!said.contains("s3cr3t"), "{said}");
    }
}

#[tokio::test]
async fn a_request_without_an_answer_ends_at_the_limit_of_time() {
    let authority = Authority::new();
    let silent = Server::start(&authority, Answer::Never).await;
    let client = HttpClient::trusting(
        authority.certificate(),
        Limits {
            timeout: Duration::from_millis(300),
            ..Limits::default()
        },
    );

    let started = Instant::now();
    let error = client
        .post_form(&silent.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::TimedOut), "{error:?}");
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    // The server did receive the request: a time out says nothing of whether it was done.
    assert_eq!(silent.requests().len(), 1);
}

#[tokio::test]
async fn connecting_ends_at_its_own_limit_of_time() {
    let authority = Authority::new();
    // It accepts the connection but never answers the greeting of TLS.
    let mute = Listener::start().await;
    let client = HttpClient::trusting(
        authority.certificate(),
        Limits {
            connect_timeout: Duration::from_millis(300),
            ..Limits::default()
        },
    );

    let started = Instant::now();
    let error = client
        .post_form(&mute.address("https", "/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::TimedOut), "{error:?}");
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[tokio::test]
async fn a_request_is_sent_once_also_when_the_server_closes_without_an_answer() {
    let authority = Authority::new();
    let broken = Server::start(&authority, Answer::Close).await;

    let error = client_of(&authority)
        .post_form(&broken.address("/token"))
        .form(FORM)
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::Failed(_)), "{error:?}");
    assert_eq!(broken.requests().len(), 1);
}

/// Set only in the copy of the test binary the next test starts.
const IN_THE_COPY: &str = "ZGM_HTTP_CLIENT_TEST_WITH_A_PROXY";

/// The variables of a proxy point at a port where nothing listens, so a client that used them
/// would fail. A variable cannot be set in this process without `unsafe`, which this crate
/// forbids, so the test runs itself again in a copy of the binary with them set.
#[tokio::test]
async fn the_proxy_of_the_system_is_not_used() {
    if std::env::var_os(IN_THE_COPY).is_some() {
        let authority = Authority::new();
        let google = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
        let answer = client_of(&authority)
            .post_form(&google.address("/token"))
            .form(FORM)
            .call()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(google.requests().len(), 1);
        return;
    }

    let nowhere = "http://127.0.0.1:9";
    let copy = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "tests::post_form::the_proxy_of_the_system_is_not_used",
            "--exact",
        ])
        .env(IN_THE_COPY, "1")
        .env("HTTPS_PROXY", nowhere)
        .env("https_proxy", nowhere)
        .env("ALL_PROXY", nowhere)
        .env("all_proxy", nowhere)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();

    let printed = String::from_utf8_lossy(&copy.stdout);
    assert!(copy.status.success(), "{printed}");
    // The copy ran this one test, not none.
    assert!(printed.contains("test result: ok. 1 passed"), "{printed}");
}
