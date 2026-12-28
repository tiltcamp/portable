/// Turns the many spellings of a git remote into one stable identifier, so a
/// project is recognised across machines and clone methods. Anything that is
/// not a remote is kept as a plain name. Embedded credentials are dropped.
pub fn normalize(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (rest, is_url) = match raw.split_once("://") {
        Some((_, rest)) => (rest, true),
        None => (raw, false),
    };
    // Credentials can only appear before the first slash.
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let rest = match rest[..authority_end].rfind('@') {
        Some(at) => &rest[at + 1..],
        None => rest,
    };
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);

    let (host, path) = if is_url {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        (authority.split(':').next().unwrap_or(authority), path)
    } else {
        // scp-style `host:owner/repo`, or `host/owner/repo`, or just a name.
        match rest.split_once(':').or_else(|| rest.split_once('/')) {
            Some((host, path)) => (host, path),
            None => ("", rest),
        }
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let joined = match (host.is_empty(), path.is_empty()) {
        (true, _) => path.to_string(),
        (false, true) => host.to_string(),
        (false, false) => format!("{host}/{path}"),
    };
    // Hosts are case-insensitive and the big forges treat paths that way too.
    let joined = joined
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!joined.is_empty()).then_some(joined)
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn remote_spellings_agree() {
        for raw in [
            "https://github.com/Acme/App.git",
            "https://user:secret@github.com/acme/app",
            "git@github.com:acme/app.git",
            "ssh://git@github.com:22/acme/app.git/",
            "github.com/acme/app",
        ] {
            assert_eq!(
                normalize(raw).as_deref(),
                Some("github.com/acme/app"),
                "{raw}"
            );
        }
    }

    #[test]
    fn plain_names_and_blanks() {
        assert_eq!(normalize(" My  Thesis ").as_deref(), Some("my thesis"));
        assert_eq!(normalize("  "), None);
    }
}
