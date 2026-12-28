//! Who may do what: the user, and each AI app they have given a token.

use crate::{
    error::{Error, Result},
    store::{NOW, Store, new_id, secret},
    text,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    #[serde(rename = "memory:read")]
    MemoryRead,
    #[serde(rename = "memory:write")]
    MemoryWrite,
    #[serde(rename = "tools:use")]
    Tools,
    #[serde(rename = "admin")]
    Admin,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::MemoryRead => "memory:read",
            Scope::MemoryWrite => "memory:write",
            Scope::Tools => "tools:use",
            Scope::Admin => "admin",
        }
    }
}

/// Who is making a request. How they proved it is the server's concern.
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
pub struct App {
    pub id: String,
    pub name: String,
    pub read_only: bool,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NewApp {
    pub id: String,
    pub name: String,
    /// Shown once. Only its hash is stored.
    pub token: String,
}

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

impl Store {
    /// Gives an app access. Apps never get admin rights.
    pub fn add_app(&self, name: &str, read_only: bool) -> Result<NewApp> {
        let name = text::line(name);
        if name.is_empty() || name.chars().count() > 80 {
            return Err(Error::Invalid("the name must be 1 to 80 characters".into()));
        }
        let token = format!("ptbl_{}", secret()?);
        let mut scopes = vec![Scope::MemoryRead];
        if !read_only {
            // Nobody can say what other servers' tools might change.
            scopes.extend([Scope::MemoryWrite, Scope::Tools]);
        }
        let id = new_id();
        self.conn().execute(
            &format!(
                "INSERT INTO apps (id, name, scopes, token_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, {NOW})"
            ),
            params![
                id,
                name,
                serde_json::to_string(&scopes).expect("plain data"),
                hash(&token)
            ],
        )?;
        Ok(NewApp { id, name, token })
    }

    /// Those with access now.
    pub fn apps(&self) -> Result<Vec<App>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, scopes, created_at, last_used_at
             FROM apps WHERE revoked_at IS NULL ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(App {
                id: r.get(0)?,
                name: r.get(1)?,
                read_only: !parse_scopes(&r.get::<_, String>(2)?).contains(&Scope::MemoryWrite),
                created_at: r.get(3)?,
                last_used_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ends an app's access for good.
    pub fn revoke_app(&self, id: &str) -> Result<()> {
        let changed = self.conn().execute(
            &format!("UPDATE apps SET revoked_at = {NOW} WHERE id = ?1 AND revoked_at IS NULL"),
            [id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound(format!("connected app {id}")));
        }
        Ok(())
    }

    /// Whose token this is. Looking up by hash of a 256-bit random secret
    /// leaves nothing useful to learn from timing.
    pub fn identify(&self, token: &str) -> Result<Option<Caller>> {
        let caller = self
            .conn()
            .query_row(
                "SELECT id, name, scopes FROM apps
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
            // At most one write a minute per app.
            self.conn().execute(
                &format!(
                    "UPDATE apps SET last_used_at = {NOW} WHERE id = ?1 AND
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
