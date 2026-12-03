//! A tour of `zgm-http-client`: one run that uses everything the client offers and prints what
//! happens. It sends requests over the internet to Google and to Instagram, with made-up
//! values, so both refuse them; everything else is refused by the client before anything is
//! sent.
//!
//! ```bash
//! cargo run --example tour
//! ```

use std::time::{Duration, Instant};

use zgm_http_client::{HttpClient, HttpClientError, Response, Retry};

/// The form of Google's exchange of a `code` for tokens, all made up.
const GOOGLE_FORM: [(&str, &str); 5] = [
    ("code", "4/0Ab-made-up"),
    ("client_id", "made-up.apps.googleusercontent.com"),
    ("client_secret", "made-up"),
    ("redirect_uri", "https://example.com/back"),
    ("grant_type", "authorization_code"),
];

/// The fields of Instagram's exchange of a token of an hour for one of 60 days, made up.
const INSTAGRAM_QUERY: [(&str, &str); 3] = [
    ("grant_type", "ig_exchange_token"),
    ("client_secret", "made-up"),
    ("access_token", "made-up"),
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ---- Making the client: once, when the program starts, then cloned -------------------

    // 5 s to connect, 30 s for a request, 1 MiB of an answer.
    let client = HttpClient::builder().build()?;
    // Other limits, e.g. for a big file sent or fetched; a limit can be changed, not removed.
    let _patient = HttpClient::builder()
        .timeout(Duration::from_mins(5))
        .max_answer_size(100 * 1024 * 1024)
        .build()?;

    // ---- A form, as `finish` of `zgm-integrations` sends one to Google -------------------

    println!("Google, for a made-up code: every answer is an answer, whatever its status");
    let answer = client
        .post_form("https://oauth2.googleapis.com/token")
        .form(GOOGLE_FORM)
        .call()
        .await;
    print_outcome(&answer);

    println!("\nThe same, with every status from 400 named an error");
    let answer = client
        .post_form("https://oauth2.googleapis.com/token")
        .form(GOOGLE_FORM)
        .error_statuses(400..=599)
        .call()
        .await;
    print_outcome(&answer);

    // ---- A GET with its fields in the address, as Instagram's exchange of a token --------

    println!("\nInstagram, for a made-up token: the fields are encoded by the client");
    let answer = client
        .get("https://graph.instagram.com/access_token")
        .query(INSTAGRAM_QUERY)
        .call()
        .await;
    print_outcome(&answer);

    // ---- Tries more: only when the server surely did not do it ---------------------------

    println!("\nGoogle again, with up to 2 tries more: a refusal is not tried again");
    let started = Instant::now();
    let answer = client
        .post_form("https://oauth2.googleapis.com/token")
        .form(GOOGLE_FORM)
        .retry(Retry::times(2))
        .call()
        .await;
    print_outcome(&answer);
    println!("  (one try, in {} ms)", started.elapsed().as_millis());

    // ---- What the client refuses before anything is sent ---------------------------------

    println!("\nRefused before anything is sent:");
    let refused = [
        ("an address of HTTP", "http://oauth2.googleapis.com/token"),
        (
            "the keys of a server in a cloud",
            "https://169.254.169.254/latest/meta-data/",
        ),
        ("this server, by its name", "https://localhost/"),
        ("this server, as one number", "https://2130706433/"),
        ("a private network", "https://192.168.0.1/"),
        ("not an address", "oauth2.googleapis.com/token"),
    ];
    for (what, address) in refused {
        let answer = client.post_form(address).form([("a", "b")]).call().await;
        match answer {
            Err(error) => println!("  {what}: {error}"),
            Ok(answer) => println!("  {what}: answered {}, not refused!", answer.status()),
        }
    }

    Ok(())
}

/// Prints the status and the body of an answer, or the error. The bodies here are refusals of
/// made-up values; a body with a real token is not for printing.
fn print_outcome(answer: &Result<Response, HttpClientError>) {
    match answer {
        Ok(answer) => println!(
            "  answered {}: {}",
            answer.status(),
            String::from_utf8_lossy(answer.body()).trim()
        ),
        Err(HttpClientError::Status(answer)) => println!(
            "  error of the status {}, the answer kept: {}",
            answer.status(),
            String::from_utf8_lossy(answer.body()).trim()
        ),
        Err(error) => println!("  error: {error}"),
    }
}
