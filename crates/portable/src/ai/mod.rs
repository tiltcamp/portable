//! Asking an AI something, whichever one the user has.
//!
//! There is one kind of request: instructions and some text go in, and JSON of
//! a given shape comes out. It can come from one of the [`apps`] on this
//! computer, all of which are used unless the user says otherwise, or from one
//! of the [`services`] they add. [`ask`] picks one: whichever comes first or has the most of its plan left,
//! moving on to the next if it can't answer. What needs an AI never has to know
//! which it got.

mod apps;
mod services;

use crate::{
    error::{Error, Result},
    operation::{Nothing, Operation, Portable, op},
    programs,
    store::Store,
};
use anyhow::Context;
use apps::{APPS, App, UNSUPPORTED};
use futures::future::join_all;
use schemars::{JsonSchema, generate::SchemaSettings, transform::transform_subschemas};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use services::{Connection, SERVICES, Service};
use std::{collections::BTreeSet, time::Duration};

const SETTING: &str = "ai";
/// What work the user didn't start leaves of a plan, so that they never find
/// it used up by something they weren't watching.
const RESERVE: f64 = 20.0;
/// How long what an app says about its plan stays good enough to choose by.
const FRESH: Duration = Duration::from_secs(5 * 60);
/// Thinking hard about a lot of text takes a while, more so on a laptop's own model.
const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// How much of someone else's error message to pass on.
const MAX_ERROR: usize = 300;

pub static OPERATIONS: &[Operation] = &[
    op!(
        "ai.list",
        Nothing,
        Admin,
        [read_only],
        "List the AIs Portable could use, and those it may.",
        async |p, _i| list(&p).await?
    ),
    op!(
        "ai.accounts",
        Nothing,
        Admin,
        [read_only],
        "Ask each AI app about the user's plan and what is left of it.",
        async |p, _i| accounts(&p).await?
    ),
    op!(
        "ai.models",
        Choice,
        Admin,
        [read_only],
        "List the models a service offers, using the key we already have if none is given.",
        async |p, i| {
            let mut choice = i;
            choice.recall_key(&chosen(&p.store)?);
            match choice.ai()? {
                Ai::App(_) => json!({ "models": [] }),
                Ai::Service(service) => {
                    json!({ "models": choice.connection(service).models().await? })
                }
            }
        }
    ),
    op!(
        "ai.add",
        Choice,
        Admin,
        [],
        "Let Portable use an AI, after any others. Changes it if it is already chosen.",
        |p, caller, i| {
            add(&p.store, i)?;
            chosen(&p.store)?.to_json()
        }
    ),
    op!(
        "ai.remove",
        Which,
        Admin,
        [],
        "Stop using an AI, and forget its key.",
        |p, caller, i| {
            p.store.update_setting(SETTING, |c: &mut Chosen| {
                c.ais.retain(|a| a.id != i.id);
                if APPS.iter().any(|a| a.id == i.id) {
                    c.unwanted.insert(i.id);
                }
                Ok(())
            })?;
            chosen(&p.store)?.to_json()
        }
    ),
    op!(
        "ai.arrange",
        Arrangement,
        Admin,
        [],
        "Set which AIs to prefer.",
        |p, caller, i| {
            p.store.update_setting(SETTING, |c: &mut Chosen| {
                c.include_found();
                let place = |a: &Choice| i.order.iter().position(|id| *id == a.id);
                // Any it doesn't mention go last, as they were.
                c.ais.sort_by_key(|a| place(a).unwrap_or(usize::MAX));
                c.balance = i.balance;
                Ok(())
            })?;
            chosen(&p.store)?.to_json()
        }
    ),
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Which {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Arrangement {
    /// Ids, first choice first.
    order: Vec<String>,
    /// Prefer the plan with the most left over the first in the list.
    balance: bool,
}

/// An AI the user has chosen, and what it takes to use it.
#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
struct Choice {
    id: String,
    model: Option<String>,
    address: Option<String>,
    key: Option<String>,
}

/// Those Portable may use, first choice first. Kept in the encrypted database
/// because of the keys.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Chosen {
    ais: Vec<Choice>,
    balance: bool,
    /// Apps the user doesn't want used. Any others on this computer are.
    unwanted: BTreeSet<String>,
}

impl Default for Chosen {
    fn default() -> Self {
        Self {
            ais: Vec::new(),
            balance: true,
            unwanted: BTreeSet::new(),
        }
    }
}

enum Ai {
    App(&'static App),
    Service(&'static Service),
}

fn filled(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

impl Choice {
    fn ai(&self) -> Result<Ai> {
        let app = APPS.iter().find(|a| a.id == self.id);
        let service = SERVICES.iter().find(|s| s.id == self.id);
        app.map(Ai::App)
            .or(service.map(Ai::Service))
            .ok_or_else(|| Error::Invalid(format!("unknown AI \"{}\"", self.id)))
    }

    fn connection(&self, service: &'static Service) -> Connection<'_> {
        Connection {
            service,
            model: filled(&self.model),
            address: filled(&self.address),
            key: filled(&self.key),
        }
    }

    /// A key that is left out stays as it was, since the page can't show or
    /// send back the one we have. It only goes where it was meant to.
    fn recall_key(&mut self, chosen: &Chosen) {
        if filled(&self.key).is_none()
            && let Some(old) = chosen.ais.iter().find(|a| a.id == self.id)
            && filled(&old.address) == filled(&self.address)
        {
            self.key = old.key.clone();
        }
    }

    fn name(&self) -> String {
        match self.ai() {
            Ok(Ai::App(a)) => a.name.into(),
            Ok(Ai::Service(s)) if s.is_custom() => filled(&self.model).unwrap_or(s.name).into(),
            Ok(Ai::Service(s)) => s.name.into(),
            Err(_) => self.id.clone(),
        }
    }

    /// How many characters it can reasonably think about at once.
    fn capacity(&self) -> usize {
        match self.ai() {
            // Local models usually run with a small context.
            Ok(Ai::Service(s)) if s.local => 20_000,
            _ => 150_000,
        }
    }

    async fn ask(&self, p: &Portable, request: Request, schema: Value) -> anyhow::Result<Value> {
        let work = async {
            match self.ai()? {
                Ai::App(app) => {
                    app.ask(&p.home, filled(&self.model), request, &schema)
                        .await
                }
                Ai::Service(service) => self.connection(service).ask(request, schema).await,
            }
        };
        tokio::time::timeout(PATIENCE, work)
            .await
            .with_context(|| format!("{} took too long", self.name()))?
    }
}

impl Chosen {
    /// The apps on this computer are used unless the user says otherwise, so
    /// that nothing needs setting up. Looks for programs: see [`programs::ready`].
    fn include_found(&mut self) {
        for app in APPS.iter().filter(|a| a.here()) {
            if !self.unwanted.contains(app.id) && self.ais.iter().all(|a| a.id != app.id) {
                self.ais.push(Choice {
                    id: app.id.into(),
                    ..Choice::default()
                });
            }
        }
    }

    /// Everything but the keys.
    fn to_json(&self) -> Value {
        let ais: Vec<_> = self
            .ais
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name(),
                    "kind": a.ai().map(|ai| ai.kind()).ok(),
                    "model": a.model,
                    "address": a.address,
                    "has_key": filled(&a.key).is_some(),
                })
            })
            .collect();
        json!({ "chosen": ais, "balance": self.balance })
    }

    /// Those that could answer now, best first.
    async fn candidates(self, p: &Portable, background: bool) -> Vec<Choice> {
        let mut candidates = Vec::new();
        for choice in self.ais {
            let mut left = None;
            if let Ok(Ai::App(app)) = choice.ai() {
                let account = app.account(&p.home, FRESH).await;
                left = account.left();
                let unusable = match account.signed_in {
                    Some(false) => true,
                    // It might be on its last few percent, which we promised to leave.
                    None => background,
                    Some(true) => background && left.is_some_and(|l| l < RESERVE),
                };
                if unusable {
                    continue;
                }
            }
            candidates.push((choice, left));
        }
        order(&mut candidates, self.balance);
        candidates.into_iter().map(|(choice, _)| choice).collect()
    }
}

/// Plans come before anything else when balancing: they are already paid for,
/// and what is left of them is lost when they reset. One that is used up goes
/// last either way, in case what it told us is out of date.
fn order(candidates: &mut [(Choice, Option<f64>)], balance: bool) {
    candidates.sort_by(|(_, a), (_, b)| {
        let spent = |left: &Option<f64>| left.is_some_and(|l| l <= 0.0);
        let most = |left: &Option<f64>| {
            if balance { left.unwrap_or(-1.0) } else { 0.0 }
        };
        spent(a).cmp(&spent(b)).then(most(b).total_cmp(&most(a)))
    });
}

fn chosen(store: &Store) -> Result<Chosen> {
    let mut chosen: Chosen = store.setting(SETTING)?;
    chosen.ais.retain(|a| a.ai().is_ok());
    chosen.include_found();
    Ok(chosen)
}

pub fn any_chosen(store: &Store) -> Result<bool> {
    Ok(!chosen(store)?.ais.is_empty())
}

fn add(store: &Store, mut choice: Choice) -> Result<()> {
    let ai = choice.ai()?;
    store.update_setting(SETTING, |chosen: &mut Chosen| {
        if let Ai::Service(service) = ai {
            let invalid = |why: String| Err(Error::Invalid(why));
            choice.recall_key(chosen);
            let connection = choice.connection(service);
            if connection.model.is_none() {
                return invalid("choose a model".into());
            }
            if let Err(e) = connection.endpoint() {
                return invalid(e.to_string());
            }
            if connection.key.is_none() && !service.local && !service.is_custom() {
                return invalid(format!("{} needs a key", service.name));
            }
        }
        // So that it goes after those, as they were there first.
        chosen.include_found();
        chosen.unwanted.remove(&choice.id);
        match chosen.ais.iter_mut().find(|a| a.id == choice.id) {
            Some(old) => *old = choice,
            None => chosen.ais.push(choice),
        }
        Ok(())
    })
}

impl Ai {
    fn kind(&self) -> &'static str {
        match self {
            Ai::App(_) => "app",
            Ai::Service(s) if s.local => "local",
            Ai::Service(_) => "service",
        }
    }
}

async fn list(p: &Portable) -> Result<Value> {
    programs::ready().await;
    let mut available: Vec<_> = APPS
        .iter()
        .map(
            |a| json!({ "id": a.id, "name": a.name, "kind": Ai::App(a).kind(), "found": a.here() }),
        )
        .collect();
    let services = SERVICES.iter().map(|s| async move {
        let connection = Connection {
            service: s,
            model: None,
            address: None,
            key: None,
        };
        json!({
            "id": s.id,
            "name": s.name,
            "kind": Ai::Service(s).kind(),
            // Whether a local one is running.
            "found": !s.local || connection.models().await.is_ok(),
            "address": s.address,
        })
    });
    available.extend(join_all(services).await);
    // Worth saying we saw them, or they would seem to have been missed.
    let unsupported: Vec<_> = UNSUPPORTED
        .iter()
        .filter(|(program, ..)| programs::find(program).is_some())
        .map(|(_, name, why)| json!({ "name": name, "why": why }))
        .collect();
    let mut list = chosen(&p.store)?.to_json();
    list["available"] = json!(available);
    list["unsupported"] = json!(unsupported);
    Ok(list)
}

async fn accounts(p: &Portable) -> Result<Value> {
    programs::ready().await;
    let checks = APPS.iter().filter(|a| a.here()).map(|a| async move {
        let account = a.account(&p.home, Duration::from_secs(5)).await;
        let mut value = json!(account);
        value["left"] = json!(account.left());
        (a.id.to_string(), value)
    });
    let accounts: serde_json::Map<_, _> = join_all(checks).await.into_iter().collect();
    Ok(json!({ "accounts": accounts, "reserve": RESERVE }))
}

/// The schema of `T`, in the strict form that AI services enforce: every field
/// required, and nothing else allowed.
fn strict_schema<T: JsonSchema>() -> Value {
    fn strict(schema: &mut schemars::Schema) {
        transform_subschemas(&mut strict, schema);
        for loose in ["default", "format", "$schema", "title"] {
            schema.remove(loose);
        }
        if let Some(Value::Object(fields)) = schema.get("properties") {
            let names: Vec<_> = fields.keys().cloned().collect();
            schema.insert("required".into(), json!(names));
            schema.insert("additionalProperties".into(), json!(false));
        }
    }
    SchemaSettings::draft2020_12()
        .with(|s| s.inline_subschemas = true)
        .with_transform(strict)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

pub struct Request {
    pub instructions: &'static str,
    pub input: String,
}

/// Asks the best AI available, and says which it was. `prepare` makes the
/// request, given how many characters that one can take in. Work the user
/// isn't waiting for is `background`, and leaves them some of their plan.
/// Nothing, if none of those they chose is available.
pub async fn ask<T: DeserializeOwned + JsonSchema>(
    p: &Portable,
    background: bool,
    mut prepare: impl FnMut(usize) -> Result<Request> + Send,
) -> Result<Option<(T, String)>> {
    programs::ready().await;
    let candidates = chosen(&p.store)?.candidates(p, background).await;
    let mut problems = Vec::new();
    for choice in candidates {
        let request = tokio::task::block_in_place(|| prepare(choice.capacity()))?;
        let schema = strict_schema::<T>();
        let answer = choice.ask(p, request, schema).await.and_then(|answer| {
            serde_json::from_value(answer)
                .with_context(|| format!("{} answered in the wrong shape", choice.name()))
        });
        match answer {
            Ok(answer) => return Ok(Some((answer, choice.name()))),
            Err(e) => problems.push(format!("{e:#}")),
        }
    }
    if problems.is_empty() {
        return Ok(None);
    }
    Err(Error::Failed(problems.join(". ")))
}

/// Models like to add a word before the JSON, or a fence around it.
fn loose_json(text: &str) -> anyhow::Result<Value> {
    if let Ok(value) = serde_json::from_str(text.trim()) {
        return Ok(value);
    }
    let inside = text
        .find('{')
        .zip(text.rfind('}'))
        .and_then(|(a, b)| text.get(a..=b));
    Ok(serde_json::from_str(inside.unwrap_or(text))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dream::Plan, operation::testing::Test};

    #[test]
    fn picks_by_order_or_by_what_is_left() {
        let ids = |balance| {
            let choice = |id: &str| Choice {
                id: id.into(),
                ..Choice::default()
            };
            let mut all = vec![
                (choice("spent"), Some(0.0)),
                (choice("service"), None),
                (choice("little"), Some(10.0)),
                (choice("lots"), Some(90.0)),
            ];
            order(&mut all, balance);
            all.into_iter().map(|(c, _)| c.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(false), ["service", "little", "lots", "spent"]);
        assert_eq!(ids(true), ["lots", "little", "service", "spent"]);
    }

    #[test]
    fn choices_made_at_once_all_count() {
        let t = Test::new();
        std::thread::scope(|s| {
            for id in ["ollama", "lm-studio", "claude-code", "codex"] {
                let store = &t.portable.store;
                s.spawn(move || {
                    let choice = Choice {
                        id: id.into(),
                        model: Some("m".into()),
                        ..Choice::default()
                    };
                    add(store, choice).unwrap();
                });
            }
        });
        assert_eq!(chosen(&t.portable.store).unwrap().ais.len(), 4);
    }

    #[test]
    fn schemas_leave_nothing_open() {
        let schema = strict_schema::<Plan>();
        let change = &schema["properties"]["changes"]["items"];
        assert_eq!(change["additionalProperties"], false);
        assert_eq!(change["required"].as_array().unwrap().len(), 8);
        assert_eq!(
            change["properties"]["title"]["type"],
            json!(["string", "null"])
        );
        assert_eq!(schema["required"], json!(["changes", "questions"]));
        for loose in ["$ref", "\"default\"", "\"format\""] {
            assert!(!schema.to_string().contains(loose), "{schema}");
        }
    }
}
