//! What the tests share: secrets kept in memory, in place of a module of credentials, which
//! cannot read a secret by its UUID yet, and providers answering from memory, in place of the
//! internet, which can hold their answers back, as a provider that takes its time.

#![allow(dead_code, reason = "every test file uses only part of it")]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use uuid::Uuid;
use zgm_integrations::{
    Http, HttpAnswer, HttpError, Integrations, JobError, Secrets, SecretsError,
};

/// A secret as `write_secret` was given it: the tenant, the type and the id of its owner, its
/// name and its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub tenant_id: Uuid,
    pub owner_type: String,
    pub owner_id: Uuid,
    pub name: String,
    pub value: String,
}

/// The address of a secret of an owner: the tenant, the type and the id of its owner, and its
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    pub tenant_id: Uuid,
    pub owner_type: String,
    pub owner_id: Uuid,
    pub name: String,
}

/// Secrets of tenants by their UUIDs, and secrets of owners at their addresses as they were
/// written, kept in memory, which also remember every read and every write, in order.
#[derive(Clone, Default)]
pub struct MemorySecrets {
    values: Arc<Mutex<HashMap<(Uuid, Uuid), String>>>,
    reads: Arc<Mutex<Vec<(Uuid, Uuid)>>>,
    of_owners: Arc<Mutex<HashMap<Address, String>>>,
    reads_of_owners: Arc<Mutex<Vec<Address>>>,
    writes: Arc<Mutex<Vec<Written>>>,
    /// Whether every write fails, as a module of credentials that cannot be reached.
    refusing_writes: Arc<Mutex<bool>>,
    /// Every owner whose secrets were deleted: tenant, type and id.
    deletions: Arc<Mutex<Vec<(Uuid, String, Uuid)>>>,
    /// Whether every deletion fails.
    refusing_deletions: Arc<Mutex<bool>>,
}

impl MemorySecrets {
    /// The same secrets, with one more: `value` under `secret_id` in `tenant_id`.
    pub fn with(self, tenant_id: Uuid, secret_id: Uuid, value: &str) -> Self {
        self.values
            .lock()
            .unwrap()
            .insert((tenant_id, secret_id), value.to_owned());
        self
    }

    /// Makes every write fail from now on, or work again.
    pub fn refuse_writes(&self, refusing: bool) {
        *self.refusing_writes.lock().unwrap() = refusing;
    }

    /// Every `(tenant_id, secret_id)` the module asked for, in order.
    pub fn reads(&self) -> Vec<(Uuid, Uuid)> {
        self.reads.lock().unwrap().clone()
    }

    /// Every secret the module wrote, in order; a write that failed is not among them.
    pub fn writes(&self) -> Vec<Written> {
        self.writes.lock().unwrap().clone()
    }

    /// Every address of a secret of an owner the module read, in order.
    pub fn reads_of_owners(&self) -> Vec<Address> {
        self.reads_of_owners.lock().unwrap().clone()
    }

    /// The value of the secret of an owner as it was written last.
    pub fn of_owner(&self, address: &Address) -> Option<String> {
        self.of_owners.lock().unwrap().get(address).cloned()
    }

    /// Forgets the reads, writes and deletions remembered so far, keeping the secrets.
    pub fn forget(&self) {
        self.reads.lock().unwrap().clear();
        self.reads_of_owners.lock().unwrap().clear();
        self.writes.lock().unwrap().clear();
        self.deletions.lock().unwrap().clear();
    }

    /// Makes every deletion fail from now on, or work again.
    pub fn refuse_deletions(&self, refusing: bool) {
        *self.refusing_deletions.lock().unwrap() = refusing;
    }

    /// Every owner whose secrets the module deleted, in order: tenant, type and id.
    pub fn deletions(&self) -> Vec<(Uuid, String, Uuid)> {
        self.deletions.lock().unwrap().clone()
    }

    /// The names of the secrets an owner has now, sorted.
    pub fn names_of_owner(&self, tenant_id: Uuid, owner_type: &str, owner_id: Uuid) -> Vec<String> {
        let mut names: Vec<String> = self
            .of_owners
            .lock()
            .unwrap()
            .keys()
            .filter(|address| {
                address.tenant_id == tenant_id
                    && address.owner_type == owner_type
                    && address.owner_id == owner_id
            })
            .map(|address| address.name.clone())
            .collect();
        names.sort();
        names
    }
}

#[async_trait]
impl Secrets for MemorySecrets {
    async fn read_secret(&self, tenant_id: Uuid, secret_id: Uuid) -> Result<String, SecretsError> {
        self.reads.lock().unwrap().push((tenant_id, secret_id));
        self.values
            .lock()
            .unwrap()
            .get(&(tenant_id, secret_id))
            .cloned()
            .ok_or_else(|| SecretsError::new(format!("no secret {secret_id} in {tenant_id}")))
    }

    async fn write_secret(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
        name: &str,
        value: &str,
    ) -> Result<(), SecretsError> {
        if *self.refusing_writes.lock().unwrap() {
            return Err(SecretsError::new(
                "the module of credentials is not reached",
            ));
        }
        self.writes.lock().unwrap().push(Written {
            tenant_id,
            owner_type: owner_type.to_owned(),
            owner_id,
            name: name.to_owned(),
            value: value.to_owned(),
        });
        let address = Address {
            tenant_id,
            owner_type: owner_type.to_owned(),
            owner_id,
            name: name.to_owned(),
        };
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
        let address = Address {
            tenant_id,
            owner_type: owner_type.to_owned(),
            owner_id,
            name: name.to_owned(),
        };
        self.reads_of_owners.lock().unwrap().push(address.clone());
        self.of_owner(&address)
            .ok_or_else(|| SecretsError::new(format!("no secret at {address:?}")))
    }

    async fn delete_secrets_of_owner(
        &self,
        tenant_id: Uuid,
        owner_type: &str,
        owner_id: Uuid,
    ) -> Result<(), SecretsError> {
        if *self.refusing_deletions.lock().unwrap() {
            return Err(SecretsError::new(
                "the module of credentials is not reached",
            ));
        }
        self.deletions
            .lock()
            .unwrap()
            .push((tenant_id, owner_type.to_owned(), owner_id));
        self.of_owners.lock().unwrap().retain(|address, _| {
            !(address.tenant_id == tenant_id
                && address.owner_type == owner_type
                && address.owner_id == owner_id)
        });
        Ok(())
    }
}

/// A request as the module sent it: its method, its address and its fields, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub address: String,
    pub fields: Vec<(String, String)>,
}

impl Request {
    /// The value of a field, which must be there once.
    pub fn field(&self, name: &str) -> &str {
        let mut values = self.fields.iter().filter(|(field, _)| field == name);
        let (_, value) = values
            .next()
            .unwrap_or_else(|| panic!("no {name} in {self:?}"));
        assert!(values.next().is_none(), "{name} twice in {self:?}");
        value
    }

    /// The names of the fields, in their order.
    pub fn names(&self) -> Vec<&str> {
        self.fields.iter().map(|(name, _)| name.as_str()).collect()
    }
}

/// Providers answering from memory: the answers prepared, in order, one for each request, and
/// every request remembered. A request with no answer left fails, as one that could not be
/// sent. Between [`hold`](Self::hold) and [`release`](Self::release), a request is remembered
/// when it comes, and answered only after the release.
#[derive(Clone, Default)]
pub struct MemoryHttp {
    answers: Arc<Mutex<VecDeque<HttpAnswer>>>,
    requests: Arc<Mutex<Vec<Request>>>,
    held: Arc<Mutex<Option<Arc<Semaphore>>>>,
}

impl MemoryHttp {
    /// Providers that give these answers, a status and a body each, in order.
    pub fn answering<'a>(answers: impl IntoIterator<Item = (u16, &'a str)>) -> Self {
        let http = Self::default();
        http.prepare(answers);
        http
    }

    /// More answers, after those not given yet.
    pub fn prepare<'a>(&self, answers: impl IntoIterator<Item = (u16, &'a str)>) {
        self.answers
            .lock()
            .unwrap()
            .extend(answers.into_iter().map(|(status, body)| HttpAnswer {
                status,
                body: body.as_bytes().to_vec(),
            }));
    }

    /// Every request the module sent, in order.
    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    /// Forgets the requests remembered so far.
    pub fn forget(&self) {
        self.requests.lock().unwrap().clear();
    }

    /// Holds the answers to the requests from now on, until [`release`](Self::release).
    pub fn hold(&self) {
        *self.held.lock().unwrap() = Some(Arc::new(Semaphore::new(0)));
    }

    /// Lets every answer held go, and holds no more.
    pub fn release(&self) {
        if let Some(held) = self.held.lock().unwrap().take() {
            held.close();
        }
    }

    async fn answer(
        &self,
        method: &'static str,
        address: &str,
        fields: &[(&str, &str)],
    ) -> Result<HttpAnswer, HttpError> {
        self.requests.lock().unwrap().push(Request {
            method,
            address: address.to_owned(),
            fields: fields
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        });
        let held = self.held.lock().unwrap().clone();
        if let Some(held) = held {
            // Closed on the release: the wait ends with an error, and the answer goes.
            let _released = held.acquire().await;
        }
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| HttpError::new("the provider could not be reached"))
    }
}

#[async_trait]
impl Http for MemoryHttp {
    async fn post_form(
        &self,
        address: &str,
        form: &[(&str, &str)],
    ) -> Result<HttpAnswer, HttpError> {
        self.answer("POST", address, form).await
    }

    async fn get(&self, address: &str, query: &[(&str, &str)]) -> Result<HttpAnswer, HttpError> {
        self.answer("GET", address, query).await
    }
}

/// The module, built as an application builds it, with these secrets, providers that cannot be
/// reached, and its loop.
pub fn built(pool: &PgPool, secrets: MemorySecrets) -> Integrations {
    built_with(pool, secrets, MemoryHttp::default())
}

/// The module, built as an application builds it, with these secrets and providers, and its
/// loop.
pub fn built_with(pool: &PgPool, secrets: MemorySecrets, http: MemoryHttp) -> Integrations {
    Integrations::builder()
        .pool(pool.clone())
        .secrets(secrets)
        .http(http)
        // A failed pass shows up as notes that are not deleted, which the tests of the loop
        // wait for.
        .run_jobs_in_background(|error| eprintln!("{}: {}", error.job, error.error))
        .build()
}

/// The errors the loops of a module gave, in order.
pub type Reported = Arc<Mutex<Vec<JobError>>>;

/// The module, built as an application builds it, with these secrets and providers, and its
/// loops, whose errors go to the list it gives too.
pub fn built_reporting(
    pool: &PgPool,
    secrets: MemorySecrets,
    http: MemoryHttp,
) -> (Integrations, Reported) {
    let reported = Reported::default();
    let reported_in_loops = Arc::clone(&reported);
    let integrations = Integrations::builder()
        .pool(pool.clone())
        .secrets(secrets)
        .http(http)
        .run_jobs_in_background(move |error| reported_in_loops.lock().unwrap().push(error))
        .build();
    (integrations, reported)
}
