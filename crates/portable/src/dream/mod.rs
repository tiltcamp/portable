//! Dreaming: tidying memory while nobody is using it, with an AI the user
//! has or an app they are talking to.

mod plan;
mod record;
#[cfg(test)]
mod tests;

pub use plan::Plan;
pub use record::forget;

use crate::{
    access::Caller,
    ai::{self, Request},
    error::{Error, Result},
    operation::{Nothing, Operation, Portable, op},
    sync,
};
use plan::INSTRUCTIONS;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const SETTING: &str = "dreaming";
/// Changes worth thinking about, and how long since the last one.
const ENOUGH: i64 = 5;
const QUIET: f64 = 15.0 * 60.0;
/// A little under a day, so that it doesn't drift later each time.
const APART: f64 = 20.0 * 3600.0;

pub static OPERATIONS: &[Operation] = &[
    op!(
        "memory.tidy",
        Nothing,
        MemoryWrite,
        [agent_tool, read_only],
        "Get everything needed to tidy the user's memory, when they ask for that: merging \
         duplicates, fixing unclear memories and removing worthless ones. Then call \
         memory_tidy_apply.",
        |p, caller, _i| json!({
            "instructions": INSTRUCTIONS,
            "material": p.store.gather(100_000)?,
        })
    ),
    op!(
        "memory.tidy_apply",
        TidyApply,
        MemoryWrite,
        [agent_tool, destructive],
        "Carry out a plan made with memory_tidy. The user can undo each change in Portable. \
         Afterwards tell them briefly what changed, and ask them anything only they can settle.",
        |p, caller, i| p.store.apply(caller, &caller.name, &i.as_of, i.plan)?
    ),
    op!(
        "dream.status",
        Nothing,
        Admin,
        [read_only],
        "Whether it is dreaming now, and what is waiting for it or the user.",
        |p, caller, _i| status(p)?
    ),
    op!(
        "dream.configure",
        Settings,
        Admin,
        [],
        "Choose whether it happens by itself.",
        |p, caller, i| {
            p.store.update_setting(SETTING, |s: &mut Settings| {
                *s = i;
                Ok(())
            })?;
            status(p)?
        }
    ),
    op!(
        "dream.start",
        Nothing,
        Admin,
        [],
        "Start one now, unless one is already going.",
        |p, caller, _i| {
            start(p)?;
            status(p)?
        }
    ),
    op!(
        "dream.list",
        Limit,
        Admin,
        [read_only],
        "List what dreaming changed and why, newest first.",
        |p, caller, i| json!({ "dreams": p.store.dreams(i.limit.unwrap_or(20).clamp(1, 100))? })
    ),
    op!(
        "dream.undo",
        Item,
        Admin,
        [],
        "Undo one change made by dreaming.",
        |p, caller, i| {
            p.store.undo_dream(caller, i.item)?;
            json!({ "undone": i.item })
        }
    ),
    op!(
        "dream.answer",
        Answer,
        Admin,
        [],
        "Answer a question from dreaming, or dismiss it with an empty answer.",
        |p, caller, i| {
            p.store.answer_dream(i.item, &i.answer)?;
            json!({ "answered": i.item })
        }
    ),
];

#[derive(Deserialize, JsonSchema)]
struct TidyApply {
    /// The `as_of` you got from memory_tidy.
    as_of: String,
    #[serde(flatten)]
    plan: Plan,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Limit {
    /// 1 to 100. Defaults to 20.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Item {
    item: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    item: i64,
    answer: String,
}

/// On unless the user turns it off. It uses the AI apps they already have, and
/// leaves most of their plan alone.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Settings {
    automatic: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { automatic: true }
    }
}

/// Whether one is going on.
#[derive(Clone, Default)]
pub struct Running(Arc<AtomicBool>);

impl Running {
    fn now(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Nothing, if one is already going.
    fn begin(&self) -> Option<Turn> {
        (!self.0.swap(true, Ordering::SeqCst)).then(|| Turn(self.clone()))
    }
}

/// Lets go when the work ends, however it ends.
struct Turn(Running);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::SeqCst);
    }
}

fn status(p: &Portable) -> Result<Value> {
    let state = p.store.dream_state()?;
    Ok(json!({
        "automatic": p.store.setting::<Settings>(SETTING)?.automatic,
        "running": p.dreaming.now(),
        "changed": state.changed,
        "answered": state.answered,
        "questions": state.questions,
    }))
}

fn start(p: &Portable) -> Result<()> {
    if !ai::any_chosen(&p.store)? {
        return Err(Error::Invalid(
            "there is no AI to do it with; add one in Settings".into(),
        ));
    }
    if p.store.dream_state()?.memories == 0 {
        return Err(Error::Invalid("there are no memories yet".into()));
    }
    if let Some(turn) = p.dreaming.begin() {
        let p = p.clone();
        tokio::spawn(async move {
            let _turn = turn;
            let problem = match dream(&p, false).await {
                Ok(true) => return,
                Ok(false) => "None of your AIs is available. Check them in Settings.".into(),
                Err(e) => e.to_string(),
            };
            let _ = p.store.dream_failed(&problem);
        });
    }
    Ok(())
}

/// False if no AI is available just now.
async fn dream(p: &Portable, background: bool) -> Result<bool> {
    let mut as_of = String::new();
    let answer = ai::ask::<Plan>(p, background, |capacity| {
        let material = p.store.gather(capacity)?;
        as_of.clone_from(&material.as_of);
        Ok(Request {
            instructions: INSTRUCTIONS,
            input: serde_json::to_string(&material).expect("plain data"),
        })
    })
    .await?;
    let Some((plan, ai)) = answer else {
        return Ok(false);
    };
    let caller = Caller {
        id: "dreaming".into(),
        name: "Dreaming".into(),
        scopes: Vec::new(),
    };
    tokio::task::block_in_place(|| p.store.apply(&caller, &ai, &as_of, plan))?;
    Ok(true)
}

fn due(p: &Portable) -> Result<bool> {
    let state = p.store.dream_state()?;
    // Computers take turns, so that the first one's work reaches the others.
    let quiet = QUIET * (1 + sync::ahead(p)?) as f64;
    Ok(p.store.setting::<Settings>(SETTING)?.automatic
        && (state.changed >= ENOUGH || state.answered > 0)
        && state.quiet.is_some_and(|s| s > quiet)
        && state.last.is_none_or(|s| s > APART))
}

/// Dreams by itself while things are quiet, for as long as the server runs.
pub async fn watch(p: Portable) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        if !tokio::task::block_in_place(|| due(&p)).unwrap_or(false) {
            continue;
        }
        let Some(turn) = p.dreaming.begin() else {
            continue;
        };
        match dream(&p, true).await {
            // The user's plans are nearly used up. They will reset.
            Ok(false) => {
                drop(turn);
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
            Err(e) => {
                let _ = p.store.dream_failed(&e.to_string());
            }
            Ok(true) => {}
        }
    }
}
