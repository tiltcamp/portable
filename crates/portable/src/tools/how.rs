//! How to reach a server, read from whatever its instructions say to paste.

use crate::{
    error::{Error, Result},
    text,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Program {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        /// Where it expects to run, if anywhere in particular.
        folder: Option<PathBuf>,
    },
    Web {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

#[derive(Debug, PartialEq)]
pub struct Pasted {
    pub name: String,
    pub how: How,
}

fn invalid<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(why.into()))
}

/// Takes a web address, a command, or the JSON that most apps' settings use.
pub fn parse(pasted: &str) -> Result<Pasted> {
    let pasted = pasted.trim();
    let pasted = pasted.strip_prefix("$ ").unwrap_or(pasted);
    if pasted.is_empty() {
        return invalid("paste a web address, a command, or JSON settings");
    }
    // `"name": {…}`, as opposed to a command in quotation marks.
    let entry = |s: &str| {
        let after = s.strip_prefix('"').and_then(|s| s.split_once('"'));
        after.is_some_and(|(_, rest)| rest.trim_start().starts_with(':'))
    };
    let (name, how) = if pasted.starts_with('{') || entry(pasted) {
        json(pasted)?
    } else {
        // A command split over lines ends each with a backslash.
        let mut line = pasted.replace("\\\r\n", " ").replace("\\\n", " ");
        if cfg!(windows) {
            // There they are part of paths.
            line = line.replace('\\', "\\\\");
        }
        let words = shlex::split(&line);
        let Some(words) = words else {
            return invalid("a quotation mark in this is never closed");
        };
        match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["claude" | "codex", "mcp", "add", ..] => add_command(&words[3..])?,
            _ => (None, run(words)?),
        }
    };
    let name = name.map_or_else(|| how.name(), |n| text::line(&n));
    Ok(Pasted { name, how })
}

fn is_web(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

/// An address, or a command with any variables in front.
fn run(words: Vec<String>) -> Result<How> {
    let mut words = words.into_iter().peekable();
    let mut env = BTreeMap::new();
    while let Some((name, value)) = words.peek().and_then(|w| variable(w)) {
        env.insert(name, value);
        words.next();
    }
    let home = |word: String| match (word.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => word,
    };
    let mut words = words.map(home);
    let Some(command) = words.next() else {
        return invalid("there is no command in this");
    };
    let args: Vec<_> = words.collect();
    if !is_web(&command) {
        return How::Program {
            command,
            args,
            env,
            folder: None,
        }
        .checked();
    }
    if !args.is_empty() {
        return invalid("there is something after the web address");
    }
    How::Web {
        url: command,
        headers: BTreeMap::new(),
    }
    .checked()
}

fn variable(word: &str) -> Option<(String, String)> {
    let (name, value) = word.split_once('=')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    (!name.is_empty() && name.chars().all(plain)).then(|| (name.into(), value.into()))
}

/// Instructions often say to run `claude mcp add …` or `codex mcp add …`.
fn add_command(words: &[String]) -> Result<(Option<String>, How)> {
    let (mut keys, mut plain) = (BTreeMap::new(), Vec::new());
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let (option, attached) = match word.split_once('=') {
            Some((option, value)) if option.starts_with("--") => (option, Some(value.to_string())),
            _ => (word.as_str(), None),
        };
        let mut value = || {
            let next = attached.clone().or_else(|| words.next().cloned());
            next.ok_or_else(|| Error::Invalid(format!("{option} needs something after it")))
        };
        match option {
            "--" => {
                plain.extend(words.by_ref().cloned());
            }
            "-s" | "--scope" | "-t" | "--transport" => drop(value()?),
            "--url" => plain.push(value()?),
            "-e" | "--env" => match variable(&value()?) {
                Some((name, value)) => drop(keys.insert(name, value)),
                None => return invalid("--env needs NAME=value after it"),
            },
            "-H" | "--header" => match value()?.split_once(':') {
                Some((name, value)) => drop(keys.insert(name.trim().into(), value.trim().into())),
                None => return invalid("--header needs \"Name: value\" after it"),
            },
            _ if option.starts_with('-') => {
                return invalid(format!("Portable doesn't know what {option} means here"));
            }
            _ => {
                plain.push(word.clone());
                // After the name comes the command, whose options are its own.
                if plain.len() == 2 && !is_web(word) {
                    plain.extend(words.by_ref().cloned());
                }
            }
        }
    }
    if plain.len() < 2 {
        return invalid("this needs a name, and then a command or web address");
    }
    let name = plain.remove(0);
    let mut how = run(plain)?;
    how.give(keys);
    Ok((Some(name), how.checked()?))
}

fn json(pasted: &str) -> Result<(Option<String>, How)> {
    let whole = if pasted.starts_with('{') {
        pasted.to_string()
    } else {
        // Often only the part that goes inside is given.
        format!("{{{}}}", pasted.trim_end_matches(','))
    };
    let value: Value = match serde_json::from_str(&whole) {
        Ok(value) => value,
        Err(e) => return invalid(format!("this JSON has a mistake in it: {e}")),
    };
    let servers = ["mcpServers", "servers", "mcp"]
        .iter()
        .find_map(|k| value.get(k))
        .unwrap_or(&value);
    if let Ok(how) = How::read(servers) {
        return Ok((None, how));
    }
    let Some(servers) = servers.as_object() else {
        return invalid("there is no server in this JSON");
    };
    let mut servers = servers.iter();
    match (servers.next(), servers.next()) {
        (Some((name, entry)), None) => Ok((Some(name.clone()), How::read(entry)?)),
        (None, _) => invalid("there is no server in this JSON"),
        _ => invalid("this has more than one server; add them one at a time"),
    }
}

impl How {
    /// From an entry in an app's settings. Refuses what it can't do in full,
    /// as a server that half works is harder to understand.
    pub fn read(entry: &Value) -> Result<Self> {
        let texts = |names: &[&str]| -> Result<BTreeMap<String, String>> {
            let Some(fields) = names.iter().find_map(|n| entry.get(n)) else {
                return Ok(BTreeMap::new());
            };
            serde_json::from_value(fields.clone())
                .or_else(|_| invalid(format!("its \"{}\" isn't a list of texts", names[0])))
        };
        if entry.get("bearer_token_env_var").is_some() || entry.get("env_http_headers").is_some() {
            return invalid("its key is kept outside the app's settings, so add it by hand");
        }
        if entry["type"] == "sse" {
            return invalid("it connects in an old way (SSE) that Portable doesn't support");
        }
        let url = ["url", "serverUrl", "httpUrl"]
            .iter()
            .find_map(|k| entry[k].as_str());
        if let Some(url) = url {
            return Self::Web {
                url: url.into(),
                headers: texts(&["headers", "http_headers"])?,
            }
            .checked();
        }
        let Some(command) = entry["command"].as_str() else {
            return invalid("it has neither a command nor a web address");
        };
        let args = match entry.get("args") {
            Some(args) => serde_json::from_value(args.clone())
                .or_else(|_| invalid("its \"args\" isn't a list of texts"))?,
            None => Vec::new(),
        };
        Self::Program {
            command: command.into(),
            args,
            env: texts(&["env"])?,
            folder: entry["cwd"].as_str().map(PathBuf::from),
        }
        .checked()
    }

    pub fn checked(self) -> Result<Self> {
        let texts: Vec<&String> = match &self {
            How::Program {
                command, args, env, ..
            } => std::iter::once(command)
                .chain(args)
                .chain(env.values())
                .collect(),
            How::Web { url, headers } => {
                if !Url::parse(url).is_ok_and(|u| is_web(u.as_str()) && u.has_host()) {
                    return invalid("that isn't a web address");
                }
                std::iter::once(url).chain(headers.values()).collect()
            }
        };
        // Each app fills these in its own way, from places we can't see.
        if texts.iter().any(|t| t.contains("${")) {
            return invalid("it has a blank to fill in, marked ${…}; put the real value there");
        }
        Ok(self)
    }

    /// Adds keys that were given apart from the rest.
    pub fn give(&mut self, more: BTreeMap<String, String>) {
        match self {
            How::Program { env, .. } => env.extend(more),
            How::Web { headers, .. } => headers.extend(more),
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let (How::Program { env: keys, .. } | How::Web { headers: keys, .. }) = self;
        keys.values().map(String::as_str)
    }

    /// Enough to recognise it by. Other arguments, and the end of an address,
    /// can hold keys.
    pub fn summary(&self) -> String {
        match self {
            How::Program { command, .. } => {
                let program = last(command);
                match self.package() {
                    Some(file) if Path::new(file).is_absolute() => {
                        format!("{program} {}", last(file))
                    }
                    Some(package) => format!("{program} {package}"),
                    None => program.into(),
                }
            }
            How::Web { url, .. } => match Url::parse(url) {
                Ok(url) => url.host_str().unwrap_or_default().into(),
                Err(_) => String::new(),
            },
        }
    }

    /// What a program that runs others was asked to run.
    fn package(&self) -> Option<&str> {
        let How::Program { command, args, .. } = self else {
            return None;
        };
        let mut plain = args.iter().map(String::as_str).filter(|a| {
            !a.starts_with('-') && !["dlx", "run", "exec", "x", "tool", "/c"].contains(a)
        });
        let program = last(command);
        match program.split('.').next().unwrap_or(program) {
            // Its options come first, and many take a value.
            "docker" | "podman" => plain.rfind(|a| a.contains('/')),
            "npx" | "bunx" | "uvx" | "pnpm" | "yarn" | "npm" | "uv" | "bun" | "pipx" | "deno"
            | "node" | "python" | "python3" => plain.next(),
            "cmd" => plain.nth(1),
            _ => None,
        }
    }

    /// A guess, for the user to change.
    fn name(&self) -> String {
        let rough = match self {
            How::Program { command, .. } => {
                let package = last(self.package().unwrap_or(command));
                // Leaves out a version, and what kind of file it is.
                let package = package.split(['@', ':']).next().unwrap_or(package);
                let ending = [".js", ".mjs", ".ts", ".py", ".exe", ".cmd"];
                ending
                    .iter()
                    .find_map(|e| package.strip_suffix(e))
                    .unwrap_or(package)
                    .to_string()
            }
            How::Web { url, .. } => {
                let host = Url::parse(url).ok();
                let host = host.as_ref().and_then(Url::host_str).unwrap_or_default();
                let mut parts = host.rsplit('.');
                match (parts.next(), parts.next()) {
                    (Some(end), Some(site)) if end.parse::<u8>().is_err() => site.into(),
                    _ => host.into(),
                }
            }
        };
        let words: Vec<_> = rough
            .split(['-', '_', ' '])
            .filter(|w| !["", "mcp", "server"].contains(w))
            .collect();
        let name = if words.is_empty() {
            rough
        } else {
            words.join(" ")
        };
        let mut letters = name.chars();
        match letters.next() {
            Some(first) => first.to_uppercase().chain(letters).collect(),
            None => name,
        }
    }
}

/// The last part of a path, of either kind.
fn last(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}
