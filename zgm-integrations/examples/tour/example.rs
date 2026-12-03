//! The side of the application in the tour: its secrets in memory, in place of a module of
//! credentials such as `zgm-credentials`, and providers in memory that answer as Google and
//! Instagram do, in place of the internet and an HTTP client such as `zgm-http-client`. An
//! application writes a few lines for each function instead, as the documentation of `Secrets`
//! and `Http` shows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use uuid::Uuid;
use zgm_integrations::{Http, HttpAnswer, HttpError, Secrets, SecretsError};

/// The address of a secret of an owner: the tenant, the type and the id of the owner, the name.
type Address = (Uuid, String, Uuid, String);

/// Secrets in memory: those a person entered, by their UUIDs, and those the module writes, at
/// their addresses. A clone shares them, so the tour can look at what the module wrote.
#[derive(Clone, Default)]
pub struct AppSecrets {
    by_id: Arc<Mutex<HashMap<(Uuid, Uuid), String>>>,
    of_owners: Arc<Mutex<HashMap<Address, String>>>,
}

impl AppSecrets {
    /// Keeps a secret a person entered, e.g. the client id of the application's Google
    /// integration, under a UUID the module of credentials gave it.
    pub fn enter(&self, tenant_id: Uuid, secret_id: Uuid, value: &str) {
        self.by_id
            .lock()
            .unwrap()
            .insert((tenant_id, secret_id), value.to_owned());
    }

    /// The names of the secrets an owner has, sorted, to show what the module wrote.
    pub fn names_of(&self, tenant_id: Uuid, owner_type: &str, owner_id: Uuid) -> Vec<String> {
        let mut names: Vec<String> = self
            .of_owners
            .lock()
            .unwrap()
            .keys()
            .filter(|(tenant, kind, id, _)| {
                *tenant == tenant_id && kind == owner_type && *id == owner_id
            })
            .map(|(_, _, _, name)| name.clone())
            .collect();
        names.sort();
        names
    }
}

#[async_trait]
impl Secrets for AppSecrets {
    async fn read_secret(&self, tenant_id: Uuid, secret_id: Uuid) -> Result<String, SecretsError> {
        self.by_id
            .lock()
            .unwrap()
            .get(&(tenant_id, secret_id))
            .cloned()
            .ok_or_else(|| SecretsError::new(format!("no secret {secret_id}")))
    }

    async fn write_secret(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
        name: &str,
        value: &str,
    ) -> Result<(), SecretsError> {
        let address = (tenant_id, owner_type.to_owned(), owner_id, name.to_owned());
        self.of_owners
            .lock()
            .unwrap()
            .insert(address, value.to_owned());
        Ok(())
    }

    async fn read_secret_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
        name: &str,
    ) -> Result<String, SecretsError> {
        let address = (tenant_id, owner_type.to_owned(), owner_id, name.to_owned());
        self.of_owners
            .lock()
            .unwrap()
            .get(&address)
            .cloned()
            .ok_or_else(|| SecretsError::new(format!("no {name} of {owner_id}")))
    }

    async fn delete_secrets_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
    ) -> Result<(), SecretsError> {
        self.of_owners
            .lock()
            .unwrap()
            .retain(|(tenant, kind, id, _), _| {
                !(*tenant == tenant_id && kind == owner_type && *id == owner_id)
            });
        Ok(())
    }
}

/// Google and Instagram in memory: each answers as its documentation shows, and every request
/// is printed with the names of its fields and its `grant_type`, never a value that is secret.
/// Google's first token lives five minutes and two seconds, so that a few seconds later it has
/// less than five minutes left and is refreshed; the tokens are numbered.
#[derive(Default)]
pub struct PretendProviders {
    google_tokens: Mutex<u32>,
}

impl PretendProviders {
    fn answer(&self, method: &str, address: &str, fields: &[(&str, &str)]) -> HttpAnswer {
        let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
        let grant_type = fields
            .iter()
            .find(|(name, _)| *name == "grant_type")
            .map(|(_, value)| *value)
            .unwrap_or("-");
        println!(
            "    → {method} {address}  fields: {}  grant_type: {grant_type}",
            names.join(", ")
        );

        let body = match address {
            "https://oauth2.googleapis.com/token" => {
                let mut tokens = self.google_tokens.lock().unwrap();
                *tokens += 1;
                if grant_type == "authorization_code" {
                    format!(
                        r#"{{"access_token":"ya29.a0-{tokens}","expires_in":302,
                        "refresh_token":"1//0g-anna","token_type":"Bearer",
                        "scope":"https://www.googleapis.com/auth/drive.file"}}"#
                    )
                } else {
                    format!(
                        r#"{{"access_token":"ya29.a0-{tokens}","expires_in":3599,
                        "token_type":"Bearer",
                        "scope":"https://www.googleapis.com/auth/drive.file"}}"#
                    )
                }
            }
            "https://oauth2.googleapis.com/revoke" => String::new(),
            "https://api.instagram.com/oauth/access_token" => {
                r#"{"data":[{"access_token":"IGQ-short","user_id":"17841400",
                "permissions":"instagram_business_basic,instagram_business_content_publish"}]}"#
                    .to_owned()
            }
            "https://graph.instagram.com/access_token" => {
                r#"{"access_token":"IGQ-long","token_type":"bearer","expires_in":5183944}"#
                    .to_owned()
            }
            _ => {
                return HttpAnswer {
                    status: 404,
                    body: Vec::new(),
                };
            }
        };
        HttpAnswer {
            status: 200,
            body: body.into_bytes(),
        }
    }
}

#[async_trait]
impl Http for PretendProviders {
    async fn post_form(
        &self,
        address: &str,
        form: &[(&str, &str)],
    ) -> Result<HttpAnswer, HttpError> {
        Ok(self.answer("POST", address, form))
    }

    async fn get(&self, address: &str, query: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
        Ok(self.answer("GET", address, query))
    }
}
