//! A picture for each server, for those Portable has no logo for. It comes from
//! the server, or else its website, and a copy is kept so that looking at the
//! Tools page contacts nobody. Servers work the same without one.

use super::{How, Servers};
use crate::{error::Result, store::Store, text};
use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use reqwest::{Client, Url, redirect::Policy};
use rmcp::model::{Icon, IconTheme, Implementation, ServerPeerInfo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// The setting that holds [`Icons`]. It is apart from the servers, which are
/// read each time a tool is used.
const SETTING: &str = "tool_icons";
const MAX_BYTES: usize = 100_000;
/// How many of those a server names are tried.
const TRIES: usize = 4;
/// The width it is shown at, on a sharp screen.
const WIDTH: u32 = 56;

/// By server. One that turned out to have none is in here too, so that it isn't
/// asked again each time it is used.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Icons(BTreeMap<String, Option<Kept>>);

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// Changes when the picture does.
    version: String,
    /// All of it, as a `data:` address.
    image: String,
}

impl Icons {
    pub fn load(store: &Store) -> Result<Self> {
        store.setting(SETTING)
    }

    pub fn looked(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub fn version(&self, id: &str) -> Option<&str> {
        Some(&self.0.get(id)?.as_ref()?.version)
    }

    pub fn image(&self, id: &str) -> Option<&str> {
        Some(&self.0.get(id)?.as_ref()?.image)
    }
}

pub fn forget(store: &Store, id: &str) -> Result<()> {
    store.update_setting(SETTING, |icons: &mut Icons| {
        icons.0.remove(id);
        Ok(())
    })
}

/// Looks for one in the background, as nothing has to wait for it.
pub fn look(store: &Arc<Store>, id: &str, how: &How, info: Option<Arc<ServerPeerInfo>>) {
    let (store, id, how) = (store.clone(), id.to_string(), how.clone());
    tokio::spawn(async move {
        let about = info.as_ref().and_then(|i| i.server_info.as_ref());
        let image = find(&how, about).await;
        // Only a missing picture is at stake.
        let _ = keep(&store, &id, image);
    });
}

fn keep(store: &Store, id: &str, image: Option<String>) -> Result<()> {
    // It may have been removed meanwhile.
    if Servers::load(store)?.get(id).is_err() {
        return Ok(());
    }
    store.update_setting(SETTING, |icons: &mut Icons| {
        let kept = image.map(|image| Kept {
            version: text::hex(&Sha256::digest(&image))[..16].into(),
            image,
        });
        // A site that is down for a moment doesn't cost it the one it had.
        if kept.is_some() || !icons.looked(id) {
            icons.0.insert(id.into(), kept);
        }
        Ok(())
    })
}

async fn find(how: &How, about: Option<&Implementation>) -> Option<String> {
    let http = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 5 && public(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .ok()?;
    for address in candidates(how, about) {
        let bytes = match address.strip_prefix("data:") {
            Some(data) => decode(data),
            None => fetch(&http, &address).await,
        };
        if let Some(image) = bytes.as_deref().and_then(image) {
            return Some(image);
        }
    }
    None
}

/// Where to look, best first.
pub(super) fn candidates(how: &How, about: Option<&Implementation>) -> Vec<String> {
    let mut icons: Vec<&Icon> = about
        .and_then(|a| a.icons.as_ref())
        .into_iter()
        .flatten()
        .collect();
    // It is shown on white.
    icons.sort_by_key(|i| (matches!(i.theme, Some(IconTheme::Dark)), misfit(i)));
    let mut all: Vec<_> = icons.iter().take(TRIES).map(|i| i.src.clone()).collect();

    let site = about
        .and_then(|a| a.website_url.as_deref())
        .and_then(|url| Url::parse(url).ok());
    all.extend(site.as_ref().and_then(favicon));
    if let How::Web { url, .. } = how
        && let Ok(mut url) = Url::parse(url)
    {
        all.extend(favicon(&url));
        // "mcp.example.com" belongs to example.com. Other names may be one of
        // many customers of whoever has the rest.
        let host = url.host_str().unwrap_or_default().to_string();
        if let Some((first, rest)) = host.split_once('.')
            && ["mcp", "api", "app", "www"].contains(&first)
            && url.set_host(Some(rest)).is_ok()
        {
            all.extend(favicon(&url));
        }
    }
    all.retain(|a| a.starts_with("data:") || Url::parse(a).is_ok_and(|url| public(&url)));
    let mut seen = Vec::new();
    all.retain(|a| !seen.contains(a) && (seen.push(a.clone()), true).1);
    all
}

/// How far its size is from the one wanted. Too small is worse than too big.
fn misfit(icon: &Icon) -> u32 {
    let misfit = |size: &String| {
        let width: u32 = match size.split_once('x') {
            Some((width, _)) => width.parse().ok()?,
            None if size == "any" => WIDTH,
            None => return None,
        };
        Some(match width.checked_sub(WIDTH) {
            Some(more) => more,
            None => 10_000 + (WIDTH - width),
        })
    };
    let sizes = icon.sizes.iter().flatten();
    sizes.filter_map(misfit).min().unwrap_or(5_000)
}

/// The address says which server the user has, and can hold a key, so only its
/// host is used.
fn favicon(url: &Url) -> Option<String> {
    Some(format!("https://{}/favicon.ico", url.host_str()?))
}

/// Whether it is a site on the internet. A server doesn't get to have Portable
/// ask for things on the user's own network.
fn public(url: &Url) -> bool {
    let private = ["localhost", "local", "internal", "lan", "home", "test"];
    url.scheme() == "https"
        && url.port().is_none()
        && url.domain().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            let last = host.rsplit_once('.').map(|(_, last)| last);
            last.is_some_and(|last| !private.contains(&last))
        })
}

async fn fetch(http: &Client, address: &str) -> Option<Vec<u8>> {
    let response = http.get(address).send().await.ok()?;
    let mut response = response.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(more) = response.chunk().await.ok()? {
        bytes.extend_from_slice(&more);
        if bytes.len() > MAX_BYTES {
            return None;
        }
    }
    Some(bytes)
}

fn decode(data: &str) -> Option<Vec<u8>> {
    if data.len() > MAX_BYTES * 3 {
        return None;
    }
    let (kind, data) = data.split_once(',')?;
    let data = percent_decode_str(data).collect::<Vec<u8>>();
    if kind.ends_with(";base64") {
        STANDARD.decode(data).ok()
    } else {
        Some(data)
    }
}

/// Goes by what it holds, as sites often answer with a page instead. Browsers
/// run nothing inside a picture, nor load what it refers to.
pub(super) fn image(bytes: &[u8]) -> Option<String> {
    let kind = match bytes {
        _ if bytes.len() > MAX_BYTES => return None,
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, 0xff, ..] => "jpeg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "webp",
        [0, 0, 1, 0, ..] => "x-icon",
        _ => {
            let text = std::str::from_utf8(bytes)
                .ok()?
                .trim_start_matches('\u{feff}');
            let text = text.trim_start();
            let starts = ["<svg", "<?xml", "<!--", "<!DOCTYPE svg"];
            let svg = starts.iter().any(|s| text.starts_with(s))
                && text.contains("<svg")
                && !text.contains("<html");
            svg.then_some("svg+xml")?
        }
    };
    Some(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(bytes)
    ))
}
