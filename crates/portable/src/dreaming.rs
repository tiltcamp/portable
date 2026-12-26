//! Runs dreaming by itself while things are quiet.

use crate::ai::{self, Allowed, Request, Unavailable};
use anyhow::{Result, bail};
use portable_core::{Caller, Store, dream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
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

/// Off until the user turns it on, because it shows their memories to an AI
/// and uses their plan or money.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    automatic: bool,
}

#[derive(Clone)]
pub struct Dreaming {
    store: Arc<Store>,
    home: Arc<Path>,
    running: Arc<AtomicBool>,
}

/// Lets go when the work ends, however it ends.
struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Dreaming {
    pub fn new(store: Arc<Store>, home: Arc<Path>) -> Self {
        Self {
            store,
            home,
            running: Arc::default(),
        }
    }

    pub fn status(&self) -> Result<Value> {
        let settings: Settings = self.store.setting(SETTING)?.unwrap_or_default();
        let state = self.store.dream_state()?;
        Ok(json!({
            "automatic": settings.automatic,
            "running": self.running.load(Ordering::SeqCst),
            "changed": state.changed,
            "answered": state.answered,
            "questions": state.questions,
        }))
    }

    pub fn set_automatic(&self, automatic: bool) -> Result<()> {
        if automatic && Allowed::load(&self.store)?.is_empty() {
            bail!("choose an AI first");
        }
        self.store.set_setting(SETTING, &Settings { automatic })?;
        Ok(())
    }

    /// Starts one because the user asked, unless one is already going.
    pub fn start(&self) -> Result<()> {
        if Allowed::load(&self.store)?.is_empty() {
            bail!("choose an AI first");
        }
        if self.store.dream_state()?.memories == 0 {
            bail!("there are no memories yet");
        }
        if let Some(running) = self.begin() {
            let this = self.clone();
            tokio::spawn(async move {
                let _running = running;
                if let Err(e) = this.dream(false).await {
                    let _ = this.store.dream_failed("", &format!("{e:#}"));
                }
            });
        }
        Ok(())
    }

    fn begin(&self) -> Option<Running> {
        let busy = self.running.swap(true, Ordering::SeqCst);
        (!busy).then(|| Running(self.running.clone()))
    }

    async fn dream(&self, background: bool) -> Result<()> {
        let mut as_of = String::new();
        let (plan, thinker) = ai::ask(&self.store, &self.home, background, |capacity| {
            let material = self.store.gather(capacity)?;
            as_of.clone_from(&material.as_of);
            Ok(Request {
                instructions: dream::INSTRUCTIONS,
                input: serde_json::to_string(&material)?,
                schema: dream::plan_schema(),
            })
        })
        .await?;
        let caller = Caller {
            id: "dreaming".into(),
            name: "Dreaming".into(),
            scopes: Vec::new(),
        };
        tokio::task::block_in_place(|| self.store.apply(&caller, &thinker, &as_of, plan))?;
        Ok(())
    }

    fn due(&self) -> Result<bool> {
        let settings: Settings = self.store.setting(SETTING)?.unwrap_or_default();
        let state = self.store.dream_state()?;
        Ok(settings.automatic
            && (state.changed >= ENOUGH || state.answered > 0)
            && state.quiet.is_some_and(|s| s > QUIET)
            && state.last.is_none_or(|s| s > APART))
    }

    pub async fn watch(self) {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if !self.due().unwrap_or(false) {
                continue;
            }
            let Some(running) = self.begin() else {
                continue;
            };
            match self.dream(true).await {
                // The user's plans are nearly used up. They will reset.
                Err(e) if e.is::<Unavailable>() => {
                    drop(running);
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                }
                Err(e) => {
                    let _ = self.store.dream_failed("", &format!("{e:#}"));
                }
                Ok(()) => {}
            }
        }
    }
}
