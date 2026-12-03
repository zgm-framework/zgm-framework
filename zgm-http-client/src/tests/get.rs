//! `HttpClient::get` against the servers of `server`: its address, and that the protections and
//! the steps of `post_form` are its own too.

use std::time::Duration;

use super::post_form::{client_of, everything_said_by};
use super::server::{Answer, Authority, Listener, Server};
use crate::client::Limits;
use crate::{HttpClient, HttpClientError, Retry};

/// The line of the request a server received, e.g. `GET /access_token?… HTTP/1.1`.
fn first_line(request: &str) -> &str {
    request.split("\r\n").next().unwrap()
}

#[tokio::test]
async fn a_get_puts_its_fields_in_the_address_encoded_and_sends_no_body() {
    let authority = Authority::new();
    let instagram = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;

    client_of(&authority)
        .get(&instagram.address("/access_token"))
        .query([
            ("grant_type", "ig_exchange_token"),
            ("client_secret", "s3cr3t"),
            // A token with the signs that would change the address unencoded.
            ("access_token", "IGQ+a b&x=y"),
        ])
        .call()
        .await
        .unwrap();

    let requests = instagram.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        first_line(&requests[0]),
        "GET /access_token?grant_type=ig_exchange_token&client_secret=s3cr3t\
         &access_token=IGQ%2Ba+b%26x%3Dy HTTP/1.1"
    );
    let (head, body) = requests[0].split_once("\r\n\r\n").unwrap();
    assert!(!head.to_lowercase().contains("content-type"), "{head}");
    assert_eq!(body, "");
}

#[tokio::test]
async fn the_fields_come_after_the_ones_the_address_has_and_a_get_without_fields_has_none() {
    let authority = Authority::new();
    let graph = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    let client = client_of(&authority);

    client
        .get(&graph.address("/me?fields=id,username"))
        .query([("access_token", "IGQ")])
        .call()
        .await
        .unwrap();
    client.get(&graph.address("/me")).call().await.unwrap();

    let requests = graph.requests();
    assert_eq!(
        first_line(&requests[0]),
        "GET /me?fields=id,username&access_token=IGQ HTTP/1.1"
    );
    assert_eq!(first_line(&requests[1]), "GET /me HTTP/1.1");
}

#[tokio::test]
async fn a_get_gives_back_every_answer_unless_its_status_is_named_an_error() {
    let authority = Authority::new();
    let refused = r#"{"error":{"message":"Invalid OAuth access token","code":190}}"#;
    let instagram = Server::start(&authority, Answer::of("400 Bad Request", &[], refused)).await;
    let client = client_of(&authority);

    let answer = client
        .get(&instagram.address("/access_token"))
        .call()
        .await
        .unwrap();
    assert_eq!(answer.status(), 400);
    assert_eq!(answer.body(), refused.as_bytes());

    let error = client
        .get(&instagram.address("/access_token"))
        .error_statuses(400..=599)
        .call()
        .await
        .unwrap_err();
    let HttpClientError::Status(answer) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(answer.body(), refused.as_bytes());
}

#[tokio::test]
async fn a_get_has_the_protections_of_the_client() {
    let authority = Authority::new();
    let impostor = Server::start(&authority, Answer::of("200 OK", &[], "{}")).await;
    let long = Server::start(&authority, Answer::of("200 OK", &[], &"x".repeat(1001))).await;
    let listener = Listener::start().await;
    let refusing_inside = HttpClient::builder().build().unwrap();
    let of_the_system = HttpClient::of_the_system_reaching_inside();
    let reading_1000_bytes = HttpClient::trusting(
        authority.certificate(),
        Limits {
            max_answer_size: 1000,
            ..Limits::default()
        },
    );
    let secret = [("client_secret", "s3cr3t")];

    let not_https = of_the_system
        .get(&listener.address("http", "/access_token"))
        .query(secret)
        .call()
        .await
        .unwrap_err();
    assert!(
        matches!(not_https, HttpClientError::NotHttps),
        "{not_https:?}"
    );

    let inside = refusing_inside
        .get(&listener.address("https", "/access_token"))
        .query(secret)
        .call()
        .await
        .unwrap_err();
    assert!(
        matches!(inside, HttpClientError::InsideAddress),
        "{inside:?}"
    );
    assert_eq!(listener.connections(), 0);

    // The secret is in the address the client sent, and in no error.
    let untrusted = of_the_system
        .get(&impostor.address("/access_token"))
        .query(secret)
        .call()
        .await
        .unwrap_err();
    assert!(
        matches!(untrusted, HttpClientError::Failed(_)),
        "{untrusted:?}"
    );
    for error in [&not_https, &inside, &untrusted] {
        let said = everything_said_by(error);
        assert!(!said.contains("s3cr3t"), "{said}");
    }

    let too_big = reading_1000_bytes
        .get(&long.address("/access_token"))
        .call()
        .await
        .unwrap_err();
    assert!(
        matches!(
            too_big,
            HttpClientError::TooBig {
                status: 200,
                limit: 1000
            }
        ),
        "{too_big:?}"
    );
}

#[tokio::test]
async fn a_get_is_tried_again_as_a_post_is() {
    let authority = Authority::new();
    let busy = Server::answering(
        &authority,
        vec![
            Answer::of("503 Service Unavailable", &[], "{}"),
            Answer::of("200 OK", &[], "{}"),
        ],
    )
    .await;
    let silent = Server::answering(
        &authority,
        vec![Answer::Never, Answer::of("200 OK", &[], "{}")],
    )
    .await;
    let impatient = HttpClient::trusting(
        authority.certificate(),
        Limits {
            timeout: Duration::from_millis(300),
            ..Limits::default()
        },
    );

    let answer = client_of(&authority)
        .get(&busy.address("/access_token"))
        .retry(Retry::times(1))
        .call()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(busy.requests().len(), 2);

    // Not after its time ran out, though it is a `GET`: the server may have done it.
    let error = impatient
        .get(&silent.address("/access_token"))
        .retry(Retry::times(3))
        .call()
        .await
        .unwrap_err();
    assert!(matches!(error, HttpClientError::TimedOut), "{error:?}");
    assert_eq!(silent.requests().len(), 1);
}
