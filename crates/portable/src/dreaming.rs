//! Runs dreaming by itself, with the AI the user chose, while things are quiet.

use crate::ai::{Choice, Request};
use anyhow::{Context, Result, bail};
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
        if automatic && Choice::load(&self.store)?.is_none() {
            bail!("choose an AI first");
        }
        self.store.set_setting(SETTING, &Settings { automatic })?;
        Ok(())
    }

    /// Starts one, unless one is already going.
    pub fn start(&self) -> Result<()> {
        let choice = Choice::load(&self.store)?.context("choose an AI first")?;
        if self.store.dream_state()?.memories == 0 {
            bail!("there are no memories yet");
        }
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let running = Running(self.running.clone());
        let this = self.clone();
        tokio::spawn(async move {
            let _running = running;
            let name = choice.name();
            if let Err(e) = this.dream(&choice, &name).await {
                let _ = this.store.dream_failed(&name, &format!("{e:#}"));
            }
        });
        Ok(())
    }

    async fn dream(&self, choice: &Choice, name: &str) -> Result<()> {
        let (store, capacity) = (self.store.clone(), choice.capacity());
        let material = tokio::task::spawn_blocking(move || store.gather(capacity)).await??;
        let request = Request {
            instructions: dream::INSTRUCTIONS,
            input: serde_json::to_string(&material)?,
            schema: dream::plan_schema(),
        };
        let answer = choice.ask(&self.home, request).await?;
        let plan = serde_json::from_value(answer)
            .with_context(|| format!("{name} answered in the wrong shape"))?;
        let (store, name) = (self.store.clone(), name.to_string());
        let caller = Caller {
            id: "dreaming".into(),
            name: "Dreaming".into(),
            scopes: Vec::new(),
        };
        tokio::task::spawn_blocking(move || store.apply(&caller, &name, &material.as_of, plan))
            .await??;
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
            if self.due().unwrap_or(false) {
                let _ = self.start();
            }
        }
    }
}
