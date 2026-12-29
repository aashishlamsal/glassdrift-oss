//! Helpers for parsing and formatting power-user settings edited via prompts
//! (custom World Clocks and custom Search Shortcuts).

use crate::settings::WorldClock;
use std::collections::BTreeMap;

/// Formats `world_clocks` as `LABEL=Windows Time Zone, ...` for prompt editing.
pub fn format_world_clocks(clocks: &[WorldClock]) -> String {
    clocks
        .iter()
        .map(|c| format!("{}={}", c.label, c.timezone))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses comma-separated `LABEL=Windows Time Zone` pairs (max 3).
/// Empty input resets to the built-in default clocks.
pub fn parse_world_clocks(input: &str) -> Result<Vec<WorldClock>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((label, tz)) = part.split_once('=') else {
            return Err(format!("Use LABEL=Time Zone format (got \"{part}\")."));
        };
        let label = label.trim();
        let tz = tz.trim();
        if label.is_empty() || tz.is_empty() {
            return Err(format!(
                "Both label and time zone are required (got \"{part}\")."
            ));
        }
        out.push(WorldClock {
            label: label.chars().take(6).collect(),
            timezone: tz.to_owned(),
        });
        if out.len() == 3 {
            break;
        }
    }
    Ok(out)
}

/// Formats `search_shortcuts` as `key=https://...{query}, ...` for prompt editing.
pub fn format_search_shortcuts(shortcuts: &BTreeMap<String, String>) -> String {
    shortcuts
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses comma-separated `key=url_template` entries.
/// Only `http://` and `https://` templates are accepted. Empty input clears all.
pub fn parse_search_shortcuts(input: &str) -> Result<BTreeMap<String, String>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut out = BTreeMap::new();
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((key, url)) = part.split_once('=') else {
            return Err(format!("Use key=https://... format (got \"{part}\")."));
        };
        let key = key.trim().to_ascii_lowercase();
        let url = url.trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return Err(format!(
                "Shortcut key must be a single word (got \"{key}\")."
            ));
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(format!(
                "URL for \"{key}\" must start with https:// or http://."
            ));
        }
        out.insert(key, url.to_owned());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_clocks_round_trip_and_validate() {
        let parsed = parse_world_clocks(
            "NYC=Eastern Standard Time, LON=GMT Standard Time, TYO=Tokyo Standard Time, EXTRA=UTC",
        )
        .unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].label, "NYC");
        assert_eq!(parsed[0].timezone, "Eastern Standard Time");
        assert_eq!(
            format_world_clocks(&parsed),
            "NYC=Eastern Standard Time, LON=GMT Standard Time, TYO=Tokyo Standard Time"
        );
        assert!(parse_world_clocks("").unwrap().is_empty());
        assert!(parse_world_clocks("NYC").is_err());
    }

    #[test]
    fn search_shortcuts_round_trip_and_reject_unsafe_schemes() {
        let parsed = parse_search_shortcuts(
            "DDG=https://duckduckgo.com/?q={query}, mdn=https://developer.mozilla.org/search?q=",
        )
        .unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed["ddg"], "https://duckduckgo.com/?q={query}");
        assert!(format_search_shortcuts(&parsed).contains("ddg=https://duckduckgo.com/"));
        assert!(parse_search_shortcuts("bad=javascript:alert(1)").is_err());
        assert!(parse_search_shortcuts("no equals").is_err());
        assert!(parse_search_shortcuts("").unwrap().is_empty());
    }
}
