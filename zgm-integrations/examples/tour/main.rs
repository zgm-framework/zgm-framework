//! A tour of `zgm-integrations`: one run that uses everything the module offers and prints what
//! happens, with Google and Instagram answering from memory. The side of the application, its
//! secrets and the pretend providers, is in `example.rs`; this file is the run.
//!
//! ```bash
//! export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres
//! cargo run --example tour
//! ```

mod example;

use std::time::Duration;

use example::{AppSecrets, PretendProviders};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;
use zgm_integrations::{Integrations, IntegrationsError, JobError, Provider};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ---- Setting up: once, when the application starts -----------------------------------

    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "set DATABASE_URL to a PostgreSQL 18 database")?;
    let pool = PgPoolOptions::new().connect(&database_url).await?;
    // The module creates and updates its own tables, in the schema `zgm_integrations`.
    zgm_integrations::migrate(&pool).await?;

    let secrets = AppSecrets::default();
    let integrations = Integrations::builder()
        .pool(pool.clone())
        .secrets(secrets.clone())
        .http(PretendProviders::default())
        // Two loops start here: one deletes the notes nobody came back for, the other refreshes
        // the tokens nobody asks for. On a new tenant they find nothing to do.
        .run_jobs_in_background(|error: JobError| {
            if let Some(connection) = &error.connection {
                println!("  ! ask {} to connect again", connection.owner_id);
            }
            println!("  ! {}: {}", error.job, error.error);
        })
        .build();

    // The tenant of the application, under which lie the integrations every company shares,
    // and Anna and Bob, as the application knows them. New ones on every run, so that runs do
    // not meet.
    let app_id = new_id(&pool).await?;
    let anna = new_id(&pool).await?;
    let bob = new_id(&pool).await?;
    let in_app = integrations.tenant_id(app_id);

    // ---- An integration: a person enters what Google gave the application ----------------

    // The client id, the client secret and the redirect URI lie in the module of credentials;
    // the integration keeps their UUIDs.
    let (client_id, client_secret, redirect_uri) = (
        new_id(&pool).await?,
        new_id(&pool).await?,
        new_id(&pool).await?,
    );
    secrets.enter(app_id, client_id, "123-abc.apps.googleusercontent.com");
    secrets.enter(app_id, client_secret, "GOCSPX-s3cr3t");
    secrets.enter(app_id, redirect_uri, "https://leads.run/back/google");
    let google = in_app
        .add_client(Provider::Google)
        .client_id_secret_id(client_id)
        .client_secret_secret_id(client_secret)
        .redirect_uri_secret_id(redirect_uri)
        .call()
        .await?;
    println!("The integration with Google: {}", google.id);

    // ---- 12:00, Anna clicks "Connect Google" ---------------------------------------------

    let link = in_app
        .integration_id(google.id)
        .start()
        .owner_id(anna)
        .scopes(["https://www.googleapis.com/auth/drive.file"])
        .call()
        .await?;
    println!("\n12:00 Anna clicks \"Connect Google\", and goes to:\n  {link}");

    // ---- 12:01, Google sends her back with a code and the state --------------------------

    let state = state_of(&link)?;
    println!("\n12:01 Anna clicks \"Allow\", and comes back with ?code=…&state=…");
    let connection = in_app
        .integration_id(google.id)
        .finish()
        .owner_id(anna)
        .state(&state)
        .code("4/0Ab-code")
        .call()
        .await?;
    println!(
        "  connected: {}, with {:?}",
        connection.id, connection.scopes
    );
    println!(
        "  its tokens, in the module of credentials: {:?}",
        secrets.names_of(app_id, "oauth_connection", connection.id)
    );

    // ---- Anna uploads a file to her Drive: the application asks for her token ------------

    println!("\nAnna uploads a file: the application asks for her token");
    let token = in_app
        .integration_id(google.id)
        .access_token()
        .owner_id(anna)
        .call()
        .await?;
    println!(
        "  {} (more than five minutes left: nothing sent)",
        token.as_str()
    );

    // The pretend Google gave a token of five minutes and two seconds; three seconds later it
    // has less than five minutes left, and the module refreshes it first.
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!("\nThree seconds later, she uploads another one");
    let token = in_app
        .integration_id(google.id)
        .access_token()
        .owner_id(anna)
        .call()
        .await?;
    println!("  {} (refreshed with her refresh token)", token.as_str());

    // ---- Instagram: the token of an hour is exchanged at once for one of 60 days ---------

    let instagram = in_app
        .add_client(Provider::Instagram)
        .client_id_secret_id(client_id)
        .client_secret_secret_id(client_secret)
        .redirect_uri_secret_id(redirect_uri)
        .call()
        .await?;
    let link = in_app
        .integration_id(instagram.id)
        .start()
        .owner_id(anna)
        .scopes([
            "instagram_business_basic",
            "instagram_business_content_publish",
        ])
        .call()
        .await?;
    println!("\nAnna connects Instagram too");
    in_app
        .integration_id(instagram.id)
        .finish()
        .owner_id(anna)
        .state(state_of(&link)?)
        .code("AQB-code")
        .call()
        .await?;
    let token = in_app
        .integration_id(instagram.id)
        .access_token()
        .owner_id(anna)
        .call()
        .await?;
    println!("  her token: {} (60 days)", token.as_str());

    // ---- What goes wrong -----------------------------------------------------------------

    println!("\nWhat goes wrong:");
    let bobs = in_app
        .integration_id(google.id)
        .access_token()
        .owner_id(bob)
        .call()
        .await;
    println!("  Bob never connected: {}", shown(bobs.map(|_| ())));
    let again = in_app
        .integration_id(google.id)
        .finish()
        .owner_id(anna)
        .state(&state)
        .code("4/0Ab-code")
        .call()
        .await;
    println!("  the way back again: {}", shown(again.map(|_| ())));

    // ---- Anna disconnects -----------------------------------------------------------------

    println!("\nAnna clicks \"Disconnect Google\"");
    in_app
        .integration_id(google.id)
        .disconnect()
        .owner_id(anna)
        .call()
        .await?;
    println!(
        "  its tokens now: {:?}",
        secrets.names_of(app_id, "oauth_connection", connection.id)
    );
    let after = in_app
        .integration_id(google.id)
        .access_token()
        .owner_id(anna)
        .call()
        .await;
    println!("  her token: {}", shown(after.map(|_| ())));
    let twice = in_app
        .integration_id(google.id)
        .disconnect()
        .owner_id(anna)
        .call()
        .await;
    println!("  she clicks again, in another tab: {}", shown(twice));

    println!("\nAnna clicks \"Disconnect Instagram\" (Instagram offers no revocation)");
    in_app
        .integration_id(instagram.id)
        .disconnect()
        .owner_id(anna)
        .call()
        .await?;
    println!("  done");

    Ok(())
}

/// A new UUID v7, from the database, as the module needs no crate for it.
async fn new_id(pool: &sqlx::PgPool) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("SELECT uuidv7()").fetch_one(pool).await
}

/// The state the link carries, which the provider gives back unchanged.
fn state_of(link: &str) -> Result<String, Box<dyn std::error::Error>> {
    let link = url::Url::parse(link)?;
    let state = link.query_pairs().find(|(name, _)| name == "state");
    Ok(state.ok_or("the link has no state")?.1.into_owned())
}

/// What a call gave, for the tour to print.
fn shown(result: Result<(), IntegrationsError>) -> String {
    match result {
        Ok(()) => "Ok".to_owned(),
        Err(error) => format!("{error:?}"),
    }
}
