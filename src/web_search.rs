//! Search-engine prefixes adapted from Smooth's GPL-3.0-only search module.

pub fn shortcut(query: &str) -> Option<(&'static str, String)> {
    let (key, rest) = query.trim().split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let (name, base) = match key.to_lowercase().as_str() {
        "yt" => ("YouTube", "https://www.youtube.com/results?search_query="),
        "gh" => ("GitHub", "https://github.com/search?q="),
        "wiki" | "w" => ("Wikipedia", "https://en.wikipedia.org/w/index.php?search="),
        "maps" => ("Google Maps", "https://www.google.com/maps/search/"),
        "so" => ("Stack Overflow", "https://stackoverflow.com/search?q="),
        "crates" => ("crates.io", "https://crates.io/search?q="),
        _ => return None,
    };
    Some((name, format!("{base}{}", crate::net::query(rest))))
}

/// Resolves a user-configured search shortcut from `settings.search_shortcuts`.
/// Templates containing `{query}` have it replaced with the URL-encoded query;
/// otherwise the encoded query is appended to the template.
pub fn custom_shortcut<'a>(
    query: &str,
    custom: &'a std::collections::BTreeMap<String, String>,
) -> Option<(&'a str, String)> {
    let (key, rest) = query.trim().split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let key_lower = key.to_ascii_lowercase();
    let (name, template) = custom
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(&key_lower))?;
    let template = template.trim();
    if !(template.starts_with("https://") || template.starts_with("http://")) {
        return None;
    }
    let encoded = crate::net::query(rest);
    let url = if template.contains("{query}") {
        template.replace("{query}", &encoded)
    } else {
        format!("{template}{encoded}")
    };
    Some((name.as_str(), url))
}

pub fn address(query: &str) -> Option<String> {
    let q = query.trim();
    if q.contains(char::is_whitespace) {
        return None;
    }
    if ["https://", "http://"]
        .iter()
        .any(|s| q.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s)))
    {
        return (q.len() > 10).then(|| q.to_string());
    }
    let host = q.split(['/', '?', '#']).next()?;
    if host.contains('@') {
        return None;
    }
    let (host, port) = host.split_once(':').unwrap_or((host, "443"));
    if port.parse::<u16>().is_err() {
        return None;
    }
    if host.eq_ignore_ascii_case("localhost") {
        return Some(format!("http://{q}"));
    }
    let tld = host.rsplit('.').next()?.to_ascii_lowercase();
    let known = [
        "com", "org", "net", "io", "dev", "pl", "eu", "de", "uk", "app", "ai", "gg", "tv", "me",
        "co", "gov", "edu", "xyz", "rs", "ca", "au", "fr", "jp", "in", "np", "info", "sh", "cloud",
        "tech", "site", "online", "store", "blog", "page", "pro", "biz", "us", "nl", "ch", "se",
        "no", "fi", "es", "it", "br", "kr", "sg", "nz", "ie", "at", "be", "cz", "dk", "pt", "is",
        "to", "fm", "ly", "cc",
    ];
    (host.contains('.') && !host.starts_with('.') && known.contains(&tld.as_str()))
        .then(|| format!("https://{q}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_encode_queries_and_accept_real_addresses_only() {
        assert_eq!(
            shortcut("yt lo-fi mix").unwrap().1,
            "https://www.youtube.com/results?search_query=lo-fi%20mix"
        );
        assert!(shortcut("unknown query").is_none());
        assert_eq!(
            address("example.com/docs").as_deref(),
            Some("https://example.com/docs")
        );
        assert_eq!(address("example.np").as_deref(), Some("https://example.np"));
        assert_eq!(
            address("localhost:3000/api").as_deref(),
            Some("http://localhost:3000/api")
        );
        assert!(address("notes.txt").is_none());
        assert!(address("example.com/path with spaces").is_none());
    }

    #[test]
    fn custom_shortcuts_support_template_and_suffix() {
        let mut custom = std::collections::BTreeMap::new();
        custom.insert("ddg".into(), "https://duckduckgo.com/?q={query}".into());
        custom.insert(
            "mdn".into(),
            "https://developer.mozilla.org/search?q=".into(),
        );
        custom.insert("bad".into(), "javascript:alert(1)".into());
        assert_eq!(
            custom_shortcut("ddg rust lang", &custom),
            Some(("ddg", "https://duckduckgo.com/?q=rust%20lang".into()))
        );
        assert_eq!(
            custom_shortcut("MDN fetch api", &custom),
            Some((
                "mdn",
                "https://developer.mozilla.org/search?q=fetch%20api".into()
            ))
        );
        assert!(custom_shortcut("bad test", &custom).is_none());
    }
}
