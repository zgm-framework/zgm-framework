//! The limit of the size of an answer, against the servers of `server`.

use std::time::{Duration, Instant};

use super::post_form::{FORM, client_of, everything_said_by};
use super::server::{Answer, Authority, Server};
use crate::client::Limits;
use crate::{HttpClient, HttpClientError};

/// A client that trusts the test authority and reads at most 1000 bytes of an answer.
fn reading_1000_bytes(authority: &Authority) -> HttpClient {
    HttpClient::trusting(
        authority.certificate(),
        Limits {
            max_answer_size: 1000,
            ..Limits::default()
        },
    )
}

async fn sent_to(client: &HttpClient, server: &Server) -> Result<crate::Response, HttpClientError> {
    client
        .post_form(&server.address("/token"))
        .form(FORM)
        .call()
        .await
}

#[tokio::test]
async fn an_answer_that_says_it_is_too_long_is_refused_without_reading_it() {
    let authority = Authority::new();
    // It says 10 GiB are coming, and sends nothing of them.
    let hostile = Server::start(
        &authority,
        Answer::Begin("HTTP/1.1 200 OK\r\nContent-Length: 10737418240\r\n\r\n".to_owned()),
    )
    .await;

    let started = Instant::now();
    let error = sent_to(&client_of(&authority), &hostile).await.unwrap_err();

    assert!(
        matches!(
            error,
            HttpClientError::TooBig {
                status: 200,
                limit: 1_048_576
            }
        ),
        "{error:?}"
    );
    // Not waiting for the body until the limit of time.
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(hostile.hung_up().await);
}

#[tokio::test]
async fn an_answer_that_comes_out_too_long_while_reading_is_refused_and_nothing_of_it_kept() {
    let authority = Authority::new();
    // No length beforehand; 600 bytes, then 401, then it keeps the connection open.
    let beginning = r#"{"access_token":"ya29.a0Af","x":""#;
    let first = format!("{beginning}{}", "x".repeat(600 - beginning.len()));
    let begun = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{}\r\n",
        first.len(),
        401,
        "y".repeat(401)
    );
    let hostile = Server::start(&authority, Answer::Begin(begun)).await;

    let error = sent_to(&reading_1000_bytes(&authority), &hostile)
        .await
        .unwrap_err();

    assert!(
        matches!(
            error,
            HttpClientError::TooBig {
                status: 200,
                limit: 1000
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "the answer, of the status 200, is longer than 1000 bytes"
    );
    let said = everything_said_by(&error);
    assert!(!said.contains("ya29"), "{said}");
    // It stopped at the limit, without waiting for the end of the body.
    assert!(hostile.hung_up().await);
}

#[tokio::test]
async fn an_answer_as_long_as_the_limit_is_read_whole_with_a_length_or_in_pieces() {
    let authority = Authority::new();
    let with_a_length =
        Server::start(&authority, Answer::of("200 OK", &[], &"x".repeat(1000))).await;
    let in_pieces = Server::start(
        &authority,
        Answer::in_pieces("200 OK", &[&"x".repeat(600), &"x".repeat(400)]),
    )
    .await;
    let client = reading_1000_bytes(&authority);

    for server in [with_a_length, in_pieces] {
        let answer = sent_to(&client, &server).await.unwrap();
        assert_eq!(answer.body(), "x".repeat(1000).as_bytes());
    }
}

#[tokio::test]
async fn the_limit_is_1_mib_unless_given() {
    let authority = Authority::new();
    let one_mib = Server::start(
        &authority,
        Answer::of("200 OK", &[], &"x".repeat(1_048_576)),
    )
    .await;
    let a_byte_more = Server::start(
        &authority,
        Answer::of("200 OK", &[], &"x".repeat(1_048_577)),
    )
    .await;
    let client = client_of(&authority);

    let answer = sent_to(&client, &one_mib).await.unwrap();
    assert_eq!(answer.body().len(), 1_048_576);

    let error = sent_to(&client, &a_byte_more).await.unwrap_err();
    assert!(
        matches!(
            error,
            HttpClientError::TooBig {
                status: 200,
                limit: 1_048_576
            }
        ),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_too_long_answer_with_a_status_named_an_error_is_too_long() {
    let authority = Authority::new();
    let failing = Server::start(
        &authority,
        Answer::of("500 Internal Server Error", &[], &"x".repeat(1001)),
    )
    .await;

    let error = reading_1000_bytes(&authority)
        .post_form(&failing.address("/token"))
        .form(FORM)
        .error_statuses(400..=599)
        .call()
        .await
        .unwrap_err();

    // There is no whole answer to put in an error of its status.
    assert!(
        matches!(
            error,
            HttpClientError::TooBig {
                status: 500,
                limit: 1000
            }
        ),
        "{error:?}"
    );
}
