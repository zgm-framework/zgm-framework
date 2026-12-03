//! Sending a request again, against the servers of `server`, and the pauses before it.

use std::time::{Duration, Instant};

use super::post_form::{FORM, client_of};
use super::server::{Answer, Authority, Listener, Server};
use crate::client::Limits;
use crate::retry::{pause, wait_before};
use crate::{HttpClient, HttpClientError, Response, Retry};

fn status(status: &str) -> Answer {
    Answer::of(status, &[], "{}")
}

fn status_with_retry_after(status: &str, retry_after: &str) -> Answer {
    Answer::of(status, &[&format!("Retry-After: {retry_after}")], "{}")
}

/// Sends the form to Kowalski's webhook on `server`, with `retry` if any.
async fn sent(
    client: &HttpClient,
    server: &Server,
    retry: Option<Retry>,
) -> Result<Response, HttpClientError> {
    client
        .post_form(&server.address("/new-lead"))
        .form(FORM)
        .maybe_retry(retry)
        .call()
        .await
}

#[tokio::test]
async fn without_a_retry_an_answer_of_503_is_given_back_at_once() {
    let authority = Authority::new();
    let webhook = Server::answering(
        &authority,
        vec![status("503 Service Unavailable"), status("200 OK")],
    )
    .await;

    let answer = sent(&client_of(&authority), &webhook, None).await.unwrap();

    assert_eq!(answer.status(), 503);
    assert_eq!(webhook.requests().len(), 1);
}

#[tokio::test]
async fn answers_of_429_and_503_are_tried_again_until_another_one_comes() {
    let authority = Authority::new();
    let webhook = Server::answering(
        &authority,
        vec![
            status("503 Service Unavailable"),
            status("429 Too Many Requests"),
            status("200 OK"),
            status("500 Internal Server Error"),
        ],
    )
    .await;

    let answer = sent(&client_of(&authority), &webhook, Some(Retry::times(3)))
        .await
        .unwrap();

    assert_eq!(answer.status(), 200);
    assert_eq!(webhook.requests().len(), 3);
}

#[tokio::test]
async fn a_try_that_could_not_connect_is_tried_again_as_nothing_was_sent() {
    let authority = Authority::new();
    let webhook = Server::answering(&authority, vec![Answer::HangUp, status("200 OK")]).await;

    let answer = sent(&client_of(&authority), &webhook, Some(Retry::times(1)))
        .await
        .unwrap();

    assert_eq!(answer.status(), 200);
    assert_eq!(webhook.connections(), 2);
    assert_eq!(webhook.requests().len(), 1);
}

#[tokio::test]
async fn connecting_that_ran_out_of_its_time_is_tried_again_as_nothing_was_sent() {
    let authority = Authority::new();
    // It accepts the connection but never answers the greeting of TLS.
    let mute = Listener::start().await;
    let client = HttpClient::trusting(
        authority.certificate(),
        Limits {
            connect_timeout: Duration::from_millis(200),
            ..Limits::default()
        },
    );

    let error = client
        .post_form(&mute.address("https", "/new-lead"))
        .form(FORM)
        .retry(Retry::times(1))
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::TimedOut), "{error:?}");
    assert_eq!(mute.connections(), 2);
}

#[tokio::test]
async fn an_answer_of_500_is_tried_again_only_when_named() {
    let authority = Authority::new();
    let answers = || vec![status("500 Internal Server Error"), status("200 OK")];
    let not_named = Server::answering(&authority, answers()).await;
    let named = Server::answering(&authority, answers()).await;
    let client = client_of(&authority);

    let answer = sent(&client, &not_named, Some(Retry::times(3)))
        .await
        .unwrap();
    assert_eq!(answer.status(), 500);
    assert_eq!(not_named.requests().len(), 1);

    let retry = Retry::times(3).also_statuses([500, 502, 504]);
    let answer = sent(&client, &named, Some(retry)).await.unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(named.requests().len(), 2);
}

#[tokio::test]
async fn after_the_last_try_the_caller_gets_what_it_gave() {
    let authority = Authority::new();
    let down = Server::start(&authority, status("503 Service Unavailable")).await;
    let client = client_of(&authority);

    let answer = sent(&client, &down, Some(Retry::times(2))).await.unwrap();
    assert_eq!(answer.status(), 503);
    assert_eq!(down.requests().len(), 3);

    // The status of the last answer, named an error, makes the error.
    let error = client
        .post_form(&down.address("/new-lead"))
        .form(FORM)
        .error_statuses(500..=599)
        .retry(Retry::times(1))
        .call()
        .await
        .unwrap_err();
    let HttpClientError::Status(answer) = &error else {
        panic!("{error:?}");
    };
    assert_eq!(answer.status(), 503);
    assert_eq!(down.requests().len(), 5);
}

#[tokio::test]
async fn a_request_that_ran_out_of_time_is_not_tried_again_as_the_server_may_have_done_it() {
    let authority = Authority::new();
    let silent = Server::answering(&authority, vec![Answer::Never, status("200 OK")]).await;
    let client = HttpClient::trusting(
        authority.certificate(),
        Limits {
            timeout: Duration::from_millis(300),
            ..Limits::default()
        },
    );

    let error = sent(&client, &silent, Some(Retry::times(3)))
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::TimedOut), "{error:?}");
    assert_eq!(silent.requests().len(), 1);
}

#[tokio::test]
async fn a_connection_broken_after_sending_is_not_tried_again_as_the_server_may_have_done_it() {
    let authority = Authority::new();
    let broken = Server::answering(&authority, vec![Answer::Close, status("200 OK")]).await;

    let error = sent(&client_of(&authority), &broken, Some(Retry::times(3)))
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::Failed(_)), "{error:?}");
    assert_eq!(broken.requests().len(), 1);
}

#[tokio::test]
async fn a_name_that_points_inside_is_not_tried_again() {
    let listener = Listener::start().await;
    let port = listener
        .address("https", "")
        .rsplit(':')
        .next()
        .unwrap()
        .to_owned();
    let client = HttpClient::builder().build().unwrap();

    let started = Instant::now();
    let error = client
        .post_form(&format!("https://localhost:{port}/new-lead"))
        .form(FORM)
        .retry(Retry::times(3))
        .call()
        .await
        .unwrap_err();

    assert!(matches!(error, HttpClientError::InsideAddress), "{error:?}");
    // Not even the first pause, of at least 0.25 s.
    assert!(started.elapsed() < Duration::from_millis(250));
}

#[tokio::test]
async fn a_retry_after_of_up_to_10_seconds_is_waited_for() {
    let authority = Authority::new();
    let busy = Server::answering(
        &authority,
        vec![
            status_with_retry_after("429 Too Many Requests", "1"),
            status("200 OK"),
        ],
    )
    .await;

    let started = Instant::now();
    let answer = sent(&client_of(&authority), &busy, Some(Retry::times(1)))
        .await
        .unwrap();

    assert_eq!(answer.status(), 200);
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[tokio::test]
async fn a_retry_after_of_more_than_10_seconds_gives_the_answer_back_at_once() {
    let authority = Authority::new();
    let busy = Server::answering(
        &authority,
        vec![
            status_with_retry_after("503 Service Unavailable", "11"),
            status("200 OK"),
        ],
    )
    .await;

    let started = Instant::now();
    let answer = sent(&client_of(&authority), &busy, Some(Retry::times(3)))
        .await
        .unwrap();

    assert_eq!(answer.status(), 503);
    assert!(started.elapsed() < Duration::from_millis(250));
    assert_eq!(busy.requests().len(), 1);
}

#[test]
fn the_pauses_double_with_every_try_up_to_10_seconds_and_are_spread_at_random() {
    let ms = Duration::from_millis;
    let ranges = [
        (1, ms(250), ms(500)),
        (2, ms(500), ms(1000)),
        (3, ms(1000), ms(2000)),
        (4, ms(2000), ms(4000)),
        (5, ms(4000), ms(8000)),
        (6, ms(5000), ms(10_000)),
        (u32::MAX, ms(5000), ms(10_000)),
    ];
    for (number, shortest, longest) in ranges {
        let pauses: Vec<Duration> = (0..200).map(|_| pause(number)).collect();
        for pause in &pauses {
            assert!(
                shortest <= *pause && *pause <= longest,
                "{number}: {pause:?}"
            );
        }
        // Spread: not all alike, and over much of the range.
        let (least, most) = (pauses.iter().min().unwrap(), pauses.iter().max().unwrap());
        assert!(
            *most - *least > (longest - shortest) / 2,
            "{number}: {least:?}–{most:?}"
        );
    }
}

#[test]
fn a_retry_after_is_waited_for_in_seconds_up_to_10_and_never_shorter_than_the_own_pause() {
    let s = Duration::from_secs;
    assert_eq!(wait_before(1, Some("3")), Some(s(3)));
    assert_eq!(wait_before(1, Some(" 10 ")), Some(s(10)));
    // Longer than the client waits, a date, or no number: not tried again.
    assert_eq!(wait_before(1, Some("11")), None);
    assert_eq!(wait_before(1, Some("Wed, 21 Oct 2015 07:28:00 GMT")), None);
    assert_eq!(wait_before(1, Some("")), None);
    assert_eq!(wait_before(1, Some("-1")), None);
    // Shorter than the own pause: the own one.
    let wait = wait_before(3, Some("0")).unwrap();
    assert!(wait >= Duration::from_secs(1), "{wait:?}");
    // No `Retry-After`: the own pause.
    let wait = wait_before(1, None).unwrap();
    assert!(Duration::from_millis(250) <= wait && wait <= Duration::from_millis(500));
}
