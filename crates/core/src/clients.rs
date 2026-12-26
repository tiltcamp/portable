use crate::{
    Error, Result, Store,
    store::{NOW, new_id},
};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Scope {
    #[serde(rename = "memory:read")]
    MemoryRead,
    #[serde(rename = "memory:write")]
    MemoryWrite,
    #[serde(rename = "admin")]
    Admin,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::MemoryRead => "memory:read",
            Scope::MemoryWrite => "memory:write",
            Scope::Admin => "admin",
        }
    }
}

/// Who is making a request. How they proved it (token today, OAuth later) is
/// the surface's concern.
#[derive(Clone, Debug)]
pub struct Caller {
    pub id: String,
    pub name: String,
    pub scopes: Vec<Scope>,
}

impl Caller {
    /// The person at the keyboard, through the CLI or UI.
    pub fn owner() -> Self {
        Self {
            id: "owner".into(),
            name: "you".into(),
            scopes: vec![Scope::Admin],
        }
    }

    pub fn require(&self, scope: Scope) -> Result<()> {
        if self.scopes.contains(&Scope::Admin) || self.scopes.contains(&scope) {
            Ok(())
        } else {
            Err(Error::Forbidden(scope.as_str()))
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Client {
    pub id: String,
    pub name: String,
    pub scopes: Vec<Scope>,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NewClient {
    pub id: String,
    pub name: String,
    /// Shown once. Only its hash is stored.
    pub token: String,
}

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

impl Store {
    /// Registers an agent. Agents never get admin rights.
    pub(crate) fn create_client(&self, name: &str, read_only: bool) -> Result<NewClient> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(Error::Invalid(
                "client name must be 1 to 80 characters".into(),
            ));
        }
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|_| Error::Random)?;
        let token: String = "ptbl_"
            .chars()
            .chain(secret.iter().flat_map(|b| hex(*b)))
            .collect();
        let mut scopes = vec![Scope::MemoryRead];
        if !read_only {
            scopes.push(Scope::MemoryWrite);
        }
        let id = new_id();
        self.conn().execute(
            &format!(
                "INSERT INTO clients (id, name, scopes, token_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, {NOW})"
            ),
            params![
                id,
                name,
                serde_json::to_string(&scopes).unwrap(),
                hash(&token)
            ],
        )?;
        Ok(NewClient {
            id,
            name: name.into(),
            token,
        })
    }

    pub(crate) fn list_clients(&self) -> Result<Vec<Client>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, scopes, created_at, last_used_at, revoked_at
             FROM clients ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Client {
                id: r.get(0)?,
                name: r.get(1)?,
                scopes: parse_scopes(&r.get::<_, String>(2)?),
                created_at: r.get(3)?,
                last_used_at: r.get(4)?,
                revoked_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn revoke_client(&self, id: &str) -> Result<()> {
        let changed = self.conn().execute(
            &format!("UPDATE clients SET revoked_at = {NOW} WHERE id = ?1 AND revoked_at IS NULL"),
            [id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("active client {id}")));
        }
        Ok(())
    }

    /// Whose token this is. Looking up by hash of a 256-bit random secret
    /// leaves nothing useful to learn from timing.
    pub fn identify(&self, token: &str) -> Result<Option<Caller>> {
        let caller = self
            .conn()
            .query_row(
                "SELECT id, name, scopes FROM clients
                 WHERE token_hash = ?1 AND revoked_at IS NULL",
                [hash(token)],
                |r| {
                    Ok(Caller {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        scopes: parse_scopes(&r.get::<_, String>(2)?),
                    })
                },
            )
            .optional()?;
        Ok(caller)
    }

    /// Resolves a bearer token and notes that it was used.
    pub fn authenticate(&self, token: &str) -> Result<Option<Caller>> {
        let caller = self.identify(token)?;
        if let Some(caller) = &caller {
            // At most one write a minute per client.
            self.conn().execute(
                &format!(
                    "UPDATE clients SET last_used_at = {NOW} WHERE id = ?1 AND
                     (last_used_at IS NULL OR
                      last_used_at < strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 minute'))"
                ),
                [&caller.id],
            )?;
        }
        Ok(caller)
    }
}

/// Unreadable scopes grant nothing.
fn parse_scopes(raw: &str) -> Vec<Scope> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn hex(byte: u8) -> [char; 2] {
    let digit = |n: u8| char::from_digit(n.into(), 16).unwrap();
    [digit(byte >> 4), digit(byte & 15)]
}
