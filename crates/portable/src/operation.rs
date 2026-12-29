//! Everything Portable can do is an [`Operation`], defined once by the feature
//! it belongs to. MCP, HTTP and the command line only pass requests on, so
//! behaviour and permissions are the same however one is reached.

use crate::{
    access::{Caller, Scope},
    ai, apps, dream,
    error::{Error, Result},
    memory,
    server::web::{self, Sessions},
    store::Store,
    sync, tools,
};
use futures::future::BoxFuture;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::{path::Path, sync::Arc};

/// The running program: what operations work with.
#[derive(Clone)]
pub struct Portable {
    pub store: Arc<Store>,
    pub home: Arc<Path>,
    pub port: u16,
    pub sessions: Arc<Sessions>,
    pub dreaming: dream::Running,
    pub tools: tools::Running,
    pub sync: sync::Running,
}

pub struct Operation {
    /// Dotted name, e.g. `memory.search`.
    pub name: &'static str,
    /// Written for the agent deciding whether to call it.
    pub description: &'static str,
    pub scope: Scope,
    /// Whether agents see it as an MCP tool. Keep this set small.
    pub agent_tool: bool,
    pub read_only: bool,
    pub destructive: bool,
    pub input_schema: fn() -> Value,
    pub handler: Handler,
}

pub enum Handler {
    /// For what only uses the database and files, which would hold up others.
    Blocking(fn(&Portable, &Caller, Value) -> Result<Value>),
    /// For what waits on other programs or the network.
    Async(fn(Portable, Value) -> BoxFuture<'static, Result<Value>>),
}

impl Operation {
    /// The only way to run an operation, so the permission check can't be skipped.
    pub async fn run(&self, portable: &Portable, caller: &Caller, input: Value) -> Result<Value> {
        caller.require(self.scope)?;
        let (portable, caller) = (portable.clone(), caller.clone());
        match self.handler {
            Handler::Async(work) => work(portable, input).await,
            Handler::Blocking(work) => {
                let work = tokio::task::spawn_blocking(move || work(&portable, &caller, input));
                match work.await {
                    Ok(result) => result,
                    Err(panic) => std::panic::resume_unwind(panic.into_panic()),
                }
            }
        }
    }

    /// Tool names can't have dots.
    pub fn tool_name(&self) -> String {
        self.name.replace('.', "_")
    }
}

/// To add a feature, add its operations here.
pub fn all() -> impl Iterator<Item = &'static Operation> {
    [
        memory::OPERATIONS,
        dream::OPERATIONS,
        tools::OPERATIONS,
        sync::OPERATIONS,
        apps::OPERATIONS,
        ai::OPERATIONS,
        web::OPERATIONS,
    ]
    .into_iter()
    .flatten()
}

pub fn find(name: &str) -> Option<&'static Operation> {
    all().find(|op| op.name == name)
}

pub fn parse<T: DeserializeOwned>(input: Value) -> Result<T> {
    serde_json::from_value(input).map_err(|e| Error::Invalid(e.to_string()))
}

/// The input of an operation that needs none.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

/// Defines an operation. Its body gives the result, as anything that can be JSON.
macro_rules! op {
    ($name:literal, $input:ty, $scope:ident, [$($flag:ident),*], $description:literal,
     |$portable:ident, $caller:ident, $in:ident| $body:expr) => {
        crate::operation::Operation {
            handler: crate::operation::Handler::Blocking(|$portable, $caller, input| {
                let _ = ($portable, $caller);
                let $in: $input = crate::operation::parse(input)?;
                Ok(serde_json::json!($body))
            }),
            ..op!(@ $name, $input, $scope, [$($flag),*], $description)
        }
    };
    ($name:literal, $input:ty, $scope:ident, [$($flag:ident),*], $description:literal,
     async |$portable:ident, $in:ident| $body:expr) => {
        crate::operation::Operation {
            handler: crate::operation::Handler::Async(|$portable, input| {
                Box::pin(async move {
                    let $in: $input = crate::operation::parse(input)?;
                    Ok(serde_json::json!($body))
                })
            }),
            ..op!(@ $name, $input, $scope, [$($flag),*], $description)
        }
    };
    (@ $name:literal, $input:ty, $scope:ident, [$($flag:ident),*], $description:literal) => {
        crate::operation::Operation {
            name: $name,
            description: $description,
            scope: crate::access::Scope::$scope,
            input_schema: || schemars::schema_for!($input).to_value(),
            $($flag: true,)*
            ..crate::operation::BLANK
        }
    };
}
pub(crate) use op;

pub const BLANK: Operation = Operation {
    name: "",
    description: "",
    scope: Scope::Admin,
    agent_tool: false,
    read_only: false,
    destructive: false,
    input_schema: || Value::Null,
    handler: Handler::Blocking(|_, _, _| Ok(Value::Null)),
};

/// For testing features by way of their operations.
#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::store::Key;
    use serde_json::json;
    use std::sync::LazyLock;

    static RUNTIME: LazyLock<tokio::runtime::Runtime> =
        LazyLock::new(|| tokio::runtime::Runtime::new().unwrap());

    pub fn wait<T>(work: impl Future<Output = T>) -> T {
        RUNTIME.block_on(work)
    }

    pub struct Test {
        pub portable: Portable,
        pub dir: tempfile::TempDir,
    }

    pub fn get(url: &str) -> String {
        let mut answer = ureq::get(url).call().unwrap();
        answer.body_mut().read_to_string().unwrap()
    }

    /// The sample tool server, for those who sign in. It stops when the test
    /// ends, however it ends.
    pub struct Sample {
        program: std::process::Child,
        pub url: String,
    }

    impl Sample {
        pub fn start(options: &[&str]) -> Self {
            #[allow(deprecated, reason = "the same as the server")]
            let ring = rustls::crypto::ring::default_provider();
            let _ = ring.install_default();
            let script = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/sample-tools.mjs"
            );
            let program = std::process::Command::new("node")
                .args([script, "--web", "0"])
                .args(options)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .expect("node, from mise");
            let mut sample = Self {
                program,
                url: String::new(),
            };
            let mut said = std::io::BufReader::new(sample.program.stdout.take().unwrap());
            std::io::BufRead::read_line(&mut said, &mut sample.url).unwrap();
            sample.url.truncate(sample.url.trim_end().len());
            sample
        }

        /// Allows it on the server's page. What the browser comes back with.
        pub fn allow(&self, sign_in_url: &str) -> String {
            let page = get(sign_in_url);
            let back = page.split("href=\"").nth(1).unwrap();
            let back = back.split('"').next().unwrap().replace("&amp;", "&");
            back.split_once('?').unwrap().1.into()
        }
    }

    impl Drop for Sample {
        fn drop(&mut self) {
            let _ = self.program.kill();
            let _ = self.program.wait();
        }
    }

    pub fn agent(name: &str) -> Caller {
        Caller {
            id: name.into(),
            name: name.into(),
            scopes: vec![Scope::MemoryRead, Scope::MemoryWrite, Scope::Tools],
        }
    }

    impl Test {
        pub fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("t.db"), &Key::Raw([7; 32])).unwrap();
            Self::with(store, dir)
        }

        pub fn with(store: Store, dir: tempfile::TempDir) -> Self {
            let portable = Portable {
                store: Arc::new(store),
                home: dir.path().into(),
                port: 0,
                sessions: Arc::default(),
                dreaming: Default::default(),
                tools: Default::default(),
                sync: Default::default(),
            };
            Self { portable, dir }
        }

        pub fn run(&self, caller: &Caller, op: &str, input: Value) -> Result<Value> {
            let op = find(op).expect(op);
            RUNTIME.block_on(op.run(&self.portable, caller, input))
        }

        pub fn agent(&self, op: &str, input: Value) -> Value {
            self.run(&agent("Agent"), op, input).unwrap()
        }

        pub fn owner(&self, op: &str, input: Value) -> Value {
            self.run(&Caller::owner(), op, input).unwrap()
        }

        pub fn add(&self, title: &str, body: &str) -> Value {
            let summary = format!("About {title}");
            self.agent(
                "memory.create",
                json!({ "title": title, "summary": summary, "body": body }),
            )
        }
    }
}
