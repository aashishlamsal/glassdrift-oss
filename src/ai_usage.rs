use crate::{net, social, widget_icons::Icon, widgets::Widget};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Metric {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub detail: String,
    pub percent: Option<u8>,
}

impl Metric {
    pub(crate) fn new(label: &str, value: String, detail: &str) -> Self {
        Self {
            label: label.into(),
            value,
            detail: detail.into(),
            percent: None,
        }
    }

    pub(crate) fn with_percent(label: &str, value: String, detail: &str, percent: u8) -> Self {
        Self {
            label: label.into(),
            value,
            detail: detail.into(),
            percent: Some(percent.min(100)),
        }
    }
}

pub type Report = Result<Vec<Metric>, String>;

pub fn appearance(widget: Widget) -> Option<(Icon, [u8; 3])> {
    use Widget::*;
    Some(match widget {
        AiLimits => (Icon::Sparkles, [16, 116, 224]),
        ChatGptUsage | CodexUsage => (Icon::OpenAi, [32, 112, 93]),
        ClaudeUsage | ClaudePlanUsage => (Icon::Claude, [181, 95, 64]),
        GeminiUsage => (Icon::Gemini, [75, 86, 190]),
        CursorUsage => (Icon::Cursor, [37, 46, 62]),
        GrokUsage => (Icon::Grok, [45, 49, 59]),
        DeepSeekBalance => (Icon::DeepSeek, [56, 94, 219]),
        GlmUsage => (Icon::Zai, [55, 63, 76]),
        OpenCodeUsage | OpenCodePlanUsage => (Icon::OpenCode, [49, 49, 56]),
        _ => return None,
    })
}

pub fn dashboard(widget: Widget) -> Option<&'static str> {
    use Widget::*;
    Some(match widget {
        ChatGptUsage => "https://chatgpt.com/",
        CodexUsage | AiLimits => "https://chatgpt.com/codex/settings/usage",
        ClaudeUsage | ClaudePlanUsage => "https://claude.ai/settings/usage",
        GeminiUsage => "https://aistudio.google.com/usage",
        CursorUsage => "https://cursor.com/dashboard/usage",
        GrokUsage => "https://grok.com/",
        DeepSeekBalance => "https://platform.deepseek.com/usage",
        GlmUsage => "https://z.ai/manage-apikey/subscription",
        OpenCodePlanUsage | OpenCodeUsage => "https://opencode.ai/",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    Claude,
    Codex,
    Gemini,
}

impl AiProvider {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Gemini];
    pub const DEFAULT: [Self; 3] = Self::ALL;

    pub fn widget(self) -> Widget {
        match self {
            Self::Claude => Widget::ClaudePlanUsage,
            Self::Codex => Widget::CodexUsage,
            Self::Gemini => Widget::GeminiUsage,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini",
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Claude => "Show Claude",
            Self::Codex => "Show Codex",
            Self::Gemini => "Show Gemini",
        }
    }

    pub fn dashboard(self) -> &'static str {
        match self {
            Self::Claude => "https://claude.ai/settings/usage",
            Self::Codex => "https://chatgpt.com/codex/settings/usage",
            Self::Gemini => "https://aistudio.google.com/usage",
        }
    }

    fn setup_hint(self) -> &'static str {
        match self {
            Self::Claude => "connect Claude Code",
            Self::Codex => "run a Codex turn",
            Self::Gemini => "use Gemini CLI",
        }
    }
}

pub fn normalize_providers(providers: &[AiProvider]) -> Vec<AiProvider> {
    let mut out = Vec::with_capacity(AiProvider::ALL.len());
    for &provider in providers {
        if !out.contains(&provider) {
            out.push(provider);
        }
    }
    if out.is_empty() {
        out.extend_from_slice(&AiProvider::DEFAULT);
    }
    out
}

pub fn ai_limits_dashboard(providers: &[AiProvider]) -> &'static str {
    normalize_providers(providers)[0].dashboard()
}

fn unavailable_message(providers: &[AiProvider]) -> String {
    let hints: Vec<_> = providers
        .iter()
        .map(|provider| provider.setup_hint())
        .collect();
    let joined = match hints.as_slice() {
        [] => return "Connect Claude Code, run a Codex turn, or use Gemini CLI.".into(),
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    };
    let mut chars = joined.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => "No AI usage sources selected.".into(),
    }
}

fn compose_ai_limits<F>(providers: &[AiProvider], mut fetch_source: F) -> Report
where
    F: FnMut(Widget) -> Option<Metric>,
{
    let active = normalize_providers(providers);
    let rows: Vec<_> = active
        .iter()
        .copied()
        .filter_map(|provider| {
            let mut row = fetch_source(provider.widget())?;
            let name = provider.label();
            if !row
                .label
                .to_ascii_lowercase()
                .contains(&name.to_ascii_lowercase())
            {
                row.label = format!("{name} {}", row.label);
            }
            Some(row)
        })
        .collect();
    available(rows, &unavailable_message(&active))
}

pub fn fetch_with_providers(
    widgets: &[Widget],
    providers: &[AiProvider],
) -> BTreeMap<Widget, Report> {
    use Widget::*;
    let data = local_file("ai-usage.json").and_then(|path| read_json(&path));
    let overrides = |widget: Widget| parse_overrides(data.as_ref()?, widget);
    let mut reports = BTreeMap::<Widget, Report>::new();
    let mut output = BTreeMap::new();
    for &widget in widgets {
        let report = if let Some(rows) = overrides(widget) {
            Ok(rows)
        } else if widget == AiLimits {
            compose_ai_limits(providers, |source| {
                reports
                    .entry(source)
                    .or_insert_with(|| overrides(source).map_or_else(|| native(source), Ok))
                    .as_ref()
                    .ok()?
                    .first()
                    .cloned()
            })
        } else {
            let source = match widget {
                ClaudeUsage => ClaudePlanUsage,
                ChatGptUsage => CodexUsage,
                _ => widget,
            };
            reports
                .entry(source)
                .or_insert_with(|| overrides(source).map_or_else(|| native(source), Ok))
                .clone()
        };
        output.insert(widget, report);
    }
    output
}

pub(crate) fn load_local_feed() -> Option<Value> {
    local_file("ai-usage.json").and_then(|path| read_json(&path))
}

pub(crate) fn load_local_override(widget: Widget) -> Option<Vec<Metric>> {
    let data = load_local_feed()?;
    parse_overrides(&data, widget)
}

pub(crate) fn parse_overrides(data: &Value, widget: Widget) -> Option<Vec<Metric>> {
    data.get(widget.uri())?
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| serde_json::from_value::<Metric>(row.clone()).ok())
                .filter(|row| !row.label.trim().is_empty() && !row.value.trim().is_empty())
                .take(3)
                .collect::<Vec<_>>()
        })
        .filter(|rows| !rows.is_empty())
}

fn native(widget: Widget) -> Report {
    use Widget::*;
    match widget {
        CodexUsage | ChatGptUsage => codex(),
        ClaudePlanUsage => claude(),
        GeminiUsage => gemini(),
        OpenCodeUsage => opencode(),
        DeepSeekBalance => deepseek(),
        GlmUsage => glm(),
        CursorUsage | GrokUsage | OpenCodePlanUsage => {
            Err("Open provider usage or configure a local feed.".into())
        }
        _ => Err("No usage source configured.".into()),
    }
}

fn local_file(name: &str) -> Option<PathBuf> {
    Some(crate::settings::Settings::path().ok()?.with_file_name(name))
}

fn read_json(path: &Path) -> Option<Value> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    serde_json::from_reader(file.take(8 * 1024 * 1024)).ok()
}

fn available(rows: Vec<Metric>, unavailable: &str) -> Report {
    if rows.is_empty() {
        Err(unavailable.into())
    } else {
        Ok(rows)
    }
}

#[cfg(test)]
fn limit(label: &str, used: &Value, reset: Option<u64>) -> Option<Metric> {
    let now = if reset.is_some() {
        SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs()
    } else {
        0
    };
    limit_at(label, used, reset, now)
}

fn limit_at(label: &str, used: &Value, reset: Option<u64>, now: u64) -> Option<Metric> {
    let used = used.as_f64()?;
    if !used.is_finite() || used < 0.0 {
        return None;
    }
    let detail = if let Some(reset) = reset {
        let minutes = reset.checked_sub(now)?.div_ceil(60);
        if minutes >= 1440 {
            format!("{}d {}h", minutes / 1440, minutes % 1440 / 60)
        } else if minutes >= 60 {
            format!("{}h {}m", minutes / 60, minutes % 60)
        } else {
            format!("{minutes}m")
        }
    } else {
        String::new()
    };
    Some(Metric {
        label: label.into(),
        value: format!("{used:.0}%"),
        detail,
        percent: Some(used.round().clamp(0.0, 100.0) as u8),
    })
}

fn claude() -> Report {
    let data = local_file("claude-usage.json").and_then(|path| read_json(&path));
    let Some(data) = data else {
        return Err("Set up the Claude Code status-line bridge.".into());
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    parse_claude(&data, now)
}

fn parse_claude(data: &Value, now: u64) -> Report {
    let rows = [
        ("five_hour", "5h used"),
        ("seven_day", "7d used"),
        ("spend_limit", "Spend used"),
    ]
    .into_iter()
    .filter_map(|(field, label)| {
        let window = &data["rate_limits"][field];
        let reset = window["resets_at"].as_u64()?;
        limit_at(label, &window["used_percentage"], Some(reset), now)
    })
    .collect();
    available(rows, "Run a Claude Code turn to update limits.")
}

fn recent_files(dir: &Path, depth: usize, extension: &str, files: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            recent_files(&path, depth - 1, extension, files);
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == extension)
            && let Ok(modified) = entry.metadata().and_then(|meta| meta.modified())
        {
            files.push((modified, path));
        }
    }
}

fn newest(dir: &Path, depth: usize, extensions: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for extension in extensions {
        recent_files(dir, depth, extension, &mut files);
    }
    files.sort_unstable_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    files.into_iter().take(12).map(|(_, path)| path).collect()
}

fn tail(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(
        file.metadata().ok()?.len().saturating_sub(512 * 1024),
    ))
    .ok()?;
    let mut data = Vec::new();
    file.take(512 * 1024).read_to_end(&mut data).ok()?;
    Some(data)
}

fn codex() -> Report {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".codex")));
    if let Some(home) = home {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        for file in newest(&home.join("sessions"), 3, &["jsonl"]) {
            let Some(data) = tail(&file) else { continue };
            if let Some(report) = parse_codex_jsonl(&data, now) {
                return report;
            }
        }
    }
    Err("Run a Codex turn to capture plan limits.".into())
}

fn parse_codex_jsonl(data: &[u8], now: u64) -> Option<Report> {
    for line in data.rsplit(|byte| *byte == b'\n') {
        if !line.windows(13).any(|part| part == b"\"token_count\"") {
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let payload = &event["payload"];
        let rates = &payload["rate_limits"];
        if payload["type"] != "token_count"
            || rates["limit_id"].as_str().is_some_and(|id| id != "codex")
            || (rates["primary"].is_null() && rates["secondary"].is_null())
        {
            continue;
        }
        let rows = ["primary", "secondary"]
            .into_iter()
            .filter_map(|field| {
                let window = &rates[field];
                let minutes = window["window_minutes"].as_u64()?;
                let label = if minutes % 1440 == 0 {
                    format!("{}d used", minutes / 1440)
                } else if minutes % 60 == 0 {
                    format!("{}h used", minutes / 60)
                } else {
                    format!("{minutes}m used")
                };
                limit_at(
                    &label,
                    &window["used_percent"],
                    Some(window["resets_at"].as_u64()?),
                    now,
                )
            })
            .collect();
        return Some(available(
            rows,
            "Run a Codex turn to update expired limits.",
        ));
    }
    None
}

fn gemini_message_tokens(message: &Value) -> Option<u64> {
    (message["type"] == "gemini")
        .then(|| message["tokens"]["total"].as_u64())
        .flatten()
}

fn parse_gemini_json(data: &Value) -> Option<Vec<Metric>> {
    let totals: Vec<u64> = data["messages"]
        .as_array()?
        .iter()
        .filter_map(gemini_message_tokens)
        .collect();
    gemini_metrics(totals)
}

fn parse_gemini_jsonl(lines: impl IntoIterator<Item = String>) -> Option<Vec<Metric>> {
    let mut messages = BTreeMap::new();
    for message in lines
        .into_iter()
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
    {
        if let (Some(id), Some(tokens)) = (message["id"].as_str(), gemini_message_tokens(&message))
        {
            messages.insert(id.to_owned(), tokens);
        }
    }
    gemini_metrics(messages.into_values().collect())
}

fn gemini_metrics(totals: Vec<u64>) -> Option<Vec<Metric>> {
    if totals.is_empty() {
        return None;
    }
    let tokens = totals.into_iter().fold(0u64, u64::saturating_add);
    Some(vec![Metric::new(
        "CLI tokens",
        social::count(tokens),
        "Latest session",
    )])
}

fn gemini() -> Report {
    let Some(home) =
        std::env::var_os("GEMINI_CLI_HOME").or_else(|| std::env::var_os("USERPROFILE"))
    else {
        return Err("Gemini CLI session directory is unavailable.".into());
    };
    for file in newest(
        &PathBuf::from(home).join(".gemini/tmp"),
        3,
        &["json", "jsonl"],
    ) {
        if !file
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("session-"))
        {
            continue;
        }
        let metrics = if file.extension().is_some_and(|ext| ext == "jsonl") {
            let Some(file) = File::open(file).ok() else {
                continue;
            };
            if file
                .metadata()
                .map_or(true, |meta| meta.len() > 8 * 1024 * 1024)
            {
                continue;
            }
            use std::io::BufRead;
            parse_gemini_jsonl(std::io::BufReader::new(file).lines().map_while(Result::ok))
        } else {
            let Some(data) = read_json(&file) else {
                continue;
            };
            parse_gemini_json(&data)
        };
        if let Some(metrics) = metrics {
            return Ok(metrics);
        }
    }
    Err("Use Gemini CLI to capture session token usage.".into())
}

fn opencode() -> Report {
    let mut child = Command::new("opencode.exe")
        .args(["stats", "--days", "7"])
        .env("NO_COLOR", "1")
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install the OpenCode executable on PATH.")?;
    let Some(stdout) = child.stdout.take() else {
        return Err("Could not read OpenCode stats.".into());
    };
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = String::new();
        let result = stdout.take(128 * 1024).read_to_string(&mut output);
        let _ = send.send(result.map(|_| output));
    });
    let output = receive.recv_timeout(Duration::from_secs(8));
    let _ = child.kill();
    let _ = child.wait();
    let output = output
        .map_err(|_| "OpenCode stats timed out.")?
        .map_err(|_| "Could not read OpenCode stats.")?;
    parse_opencode(&output)
}

fn parse_opencode(output: &str) -> Report {
    let rows = [
        ("Sessions", ["Total Sessions", "Sessions"]),
        ("Messages", ["Total Messages", "Messages"]),
        ("Est. cost", ["Total Cost", "Cost"]),
    ]
    .into_iter()
    .filter_map(|(label, aliases)| {
        let value = output.lines().find_map(|line| {
            let line = line.trim_matches(|c: char| c.is_whitespace() || "│|".contains(c));
            aliases.iter().find_map(|alias| {
                let value = line
                    .strip_prefix(alias)?
                    .trim_start_matches(|c: char| c.is_whitespace() || ":│|".contains(c));
                let value = value.split_whitespace().next()?;
                value.chars().any(|c| c.is_ascii_digit()).then_some(value)
            })
        })?;
        Some(Metric::new(label, value.into(), "Last 7 days"))
    })
    .collect();
    available(rows, "OpenCode did not return a readable usage report.")
}

pub(crate) fn parse_api_response(status: u32, bytes: &[u8]) -> Result<Value, String> {
    match status {
        200..=299 => {}
        401..=403 => {
            return Err("API access denied. Check your API key or permissions.".into());
        }
        429 => return Err("Provider rate limit reached.".into()),
        _ => {
            return Err(format!(
                "Provider returned HTTP {status}. Check API access."
            ));
        }
    }
    serde_json::from_slice(bytes).map_err(|_| "Invalid provider response.".into())
}

fn api(url: &str, variables: &[&str]) -> Result<Value, String> {
    let key = crate::credentials::get(variables)
        .ok_or_else(|| crate::credentials::CONNECT_MESSAGE.to_owned())?;
    let (status, bytes) = net::get_response(url, Some(&format!("Authorization: Bearer {key}")))?;
    parse_api_response(status, &bytes)
}

fn deepseek() -> Report {
    let data = api(
        "https://api.deepseek.com/user/balance",
        &["GLASSDRIFT_DEEPSEEK_API_KEY", "DEEPSEEK_API_KEY"],
    )?;
    parse_deepseek(&data)
}

fn parse_deepseek(data: &Value) -> Report {
    let rows = data["balance_infos"]
        .as_array()
        .into_iter()
        .flatten()
        .take(3)
        .filter_map(|balance| {
            Some(Metric::new(
                "Balance",
                balance["total_balance"].as_str()?.into(),
                balance["currency"].as_str()?,
            ))
        })
        .collect();
    available(rows, "DeepSeek did not report a balance.")
}

fn glm() -> Report {
    let data = api(
        "https://api.z.ai/api/monitor/usage/quota/limit",
        &["GLASSDRIFT_ZAI_API_KEY", "ZAI_API_KEY"],
    )?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    parse_glm(&data, now)
}

fn parse_glm(data: &Value, now: u64) -> Report {
    let rows = data["data"]["limits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let label = match row["type"].as_str()? {
                "TOKENS_LIMIT" | "CREDIT_LIMIT" => "Plan used",
                "TIME_LIMIT" => "Tools used",
                _ => return None,
            };
            let reset = row["nextResetTime"].as_u64().map(|ms| ms / 1000);
            limit_at(label, &row["percentage"], reset, now)
        })
        .take(3)
        .collect();
    available(rows, "Z.ai did not report Coding Plan limits.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn expired_limits_are_unavailable_and_zero_usage_stays_visible() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(limit("5h used", &json!(85), Some(now - 1)).is_none());
        let current = limit("5h used", &json!(0), Some(now + 3600)).unwrap();
        assert_eq!(current.percent, Some(0));
        assert_eq!(current.value, "0%");
    }

    #[test]
    fn limit_clamps_percent_and_formats_reset_durations() {
        let now = 1_700_000_000u64;

        let hours = limit_at("5h used", &json!(42.6), Some(now + 3 * 3600 + 40 * 60), now).unwrap();
        assert_eq!(hours.percent, Some(43));
        assert_eq!(hours.value, "43%");
        assert_eq!(hours.detail, "3h 40m");

        let days = limit_at(
            "7d used",
            &json!(145.4),
            Some(now + 6 * 86_400 + 23 * 3600),
            now,
        )
        .unwrap();
        assert_eq!(days.percent, Some(100));
        assert_eq!(days.value, "145%");
        assert_eq!(days.detail, "6d 23h");

        let mins = limit_at("5h used", &json!(0), Some(now + 61), now).unwrap();
        assert_eq!(mins.percent, Some(0));
        assert_eq!(mins.detail, "2m");

        let no_reset = limit_at("Plan used", &json!(100.0), None, now).unwrap();
        assert_eq!(no_reset.percent, Some(100));
        assert_eq!(no_reset.detail, "");

        assert!(limit_at("5h used", &json!(-1.0), Some(now + 60), now).is_none());
        assert!(limit_at("5h used", &json!("50"), Some(now + 60), now).is_none());
        assert!(limit_at("5h used", &Value::Null, Some(now + 60), now).is_none());
        assert!(limit_at("5h used", &json!(50), Some(now - 1), now).is_none());
    }

    #[test]
    fn claude_parser_handles_valid_missing_and_empty_payloads() {
        let now = 1_700_000_000u64;
        let sample = json!({
            "rate_limits": {
                "five_hour": { "used_percentage": 38.2, "resets_at": now + 3 * 3600 + 40 * 60 },
                "seven_day": { "used_percentage": 125, "resets_at": now + 6 * 86_400 + 23 * 3600 },
                "spend_limit": { "used_percentage": 0, "resets_at": now + 25 * 60 }
            }
        });
        let rows = parse_claude(&sample, now).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "5h used");
        assert_eq!(rows[0].percent, Some(38));
        assert_eq!(rows[0].detail, "3h 40m");
        assert_eq!(rows[1].label, "7d used");
        assert_eq!(rows[1].percent, Some(100));
        assert_eq!(rows[1].detail, "6d 23h");
        assert_eq!(rows[2].label, "Spend used");
        assert_eq!(rows[2].percent, Some(0));
        assert_eq!(rows[2].detail, "25m");

        assert!(parse_claude(&json!({}), now).is_err());
        assert!(
            parse_claude(
                &json!({ "rate_limits": { "five_hour": { "used_percentage": 20 } } }),
                now
            )
            .is_err()
        );
        assert!(
            parse_claude(
                &json!({ "rate_limits": { "five_hour": { "resets_at": now + 60 } } }),
                now
            )
            .is_err()
        );
    }

    #[test]
    fn codex_parser_handles_valid_malformed_missing_and_expired_lines() {
        let now = 1_700_000_000u64;
        let valid_line = json!({
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "limit_id": "codex",
                    "primary": {
                        "window_minutes": 300,
                        "used_percent": 62.4,
                        "resets_at": now + 3 * 3600 + 40 * 60
                    },
                    "secondary": {
                        "window_minutes": 10_080,
                        "used_percent": 112.0,
                        "resets_at": now + 6 * 86_400 + 23 * 3600
                    }
                }
            }
        });
        let other_limit = json!({
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "limit_id": "other",
                    "primary": { "window_minutes": 60, "used_percent": 99, "resets_at": now + 60 }
                }
            }
        });
        let stream = format!(
            "{valid_line}\n{other_limit}\n{{\"payload\":{{\"type\":\"token_count\" broken json\nplain line\n"
        );
        let rows = parse_codex_jsonl(stream.as_bytes(), now).unwrap().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "5h used");
        assert_eq!(rows[0].percent, Some(62));
        assert_eq!(rows[0].detail, "3h 40m");
        assert_eq!(rows[1].label, "7d used");
        assert_eq!(rows[1].percent, Some(100));
        assert_eq!(rows[1].detail, "6d 23h");

        assert!(parse_codex_jsonl(b"", now).is_none());
        assert!(parse_codex_jsonl(b"{\"type\":\"token_count\" invalid\n", now).is_none());

        let missing_fields = json!({
            "payload": {
                "type": "token_count",
                "rate_limits": {
                    "limit_id": "codex",
                    "primary": { "window_minutes": 45, "used_percent": 10 }
                }
            }
        });
        let expired_or_missing = parse_codex_jsonl(missing_fields.to_string().as_bytes(), now)
            .expect("matching token_count record should produce a report");
        assert!(expired_or_missing.is_err());
    }

    #[test]
    fn gemini_parsers_handle_json_jsonl_empty_and_malformed_inputs() {
        let session_json = json!({
            "messages": [
                { "type": "user", "tokens": { "total": 999 } },
                { "type": "gemini", "tokens": { "total": 1200 } },
                { "type": "gemini", "tokens": {} },
                { "type": "gemini", "tokens": { "total": 300 } }
            ]
        });
        let rows = parse_gemini_json(&session_json).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "CLI tokens");
        assert_eq!(rows[0].value, "1.5K");

        assert!(parse_gemini_json(&json!({ "messages": [] })).is_none());
        assert!(parse_gemini_json(&json!({})).is_none());

        let lines = vec![
            "not valid json".to_string(),
            json!({ "id": "m1", "type": "gemini", "tokens": { "total": 100 } }).to_string(),
            json!({ "id": "m1", "type": "gemini", "tokens": { "total": 450 } }).to_string(),
            json!({ "id": "m2", "type": "user", "tokens": { "total": 900 } }).to_string(),
            json!({ "id": "m3", "type": "gemini", "tokens": { "total": 50 } }).to_string(),
        ];
        let rows = parse_gemini_jsonl(lines).unwrap();
        assert_eq!(rows[0].value, "500");

        assert!(parse_gemini_jsonl(Vec::<String>::new()).is_none());
        assert!(parse_gemini_jsonl(vec!["{broken".to_string()]).is_none());
    }

    #[test]
    fn opencode_parser_handles_table_aliases_and_empty_output() {
        let table = "\
┌────────────────┬─────────┐
│ Total Sessions │ 14      │
│ Total Messages │ 328     │
│ Total Cost     │ $4.25   │
└────────────────┴─────────┘";
        let rows = parse_opencode(table).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "Sessions");
        assert_eq!(rows[0].value, "14");
        assert_eq!(rows[1].label, "Messages");
        assert_eq!(rows[1].value, "328");
        assert_eq!(rows[2].label, "Est. cost");
        assert_eq!(rows[2].value, "$4.25");

        let compact = "Sessions: 2\nCost: $0.10";
        let rows = parse_opencode(compact).unwrap();
        assert_eq!(rows.len(), 2);

        assert!(parse_opencode("").is_err());
        assert!(parse_opencode("Total Sessions: n/a\nTotal Cost: none").is_err());
    }

    #[test]
    fn deepseek_parser_handles_valid_empty_missing_and_malformed_responses() {
        let sample = json!({
            "balance_infos": [
                { "currency": "USD", "total_balance": "12.34" },
                { "currency": "CNY", "total_balance": "88.00" },
                { "currency": "EUR", "total_balance": "5.00" },
                { "currency": "GBP", "total_balance": "1.00" }
            ]
        });
        let rows = parse_deepseek(&sample).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].value, "12.34");
        assert_eq!(rows[0].detail, "USD");

        assert!(parse_deepseek(&json!({ "balance_infos": [] })).is_err());
        assert!(parse_deepseek(&json!({})).is_err());
        assert!(parse_deepseek(&json!({ "balance_infos": [{ "currency": "USD" }] })).is_err());
        assert_eq!(
            parse_api_response(200, b"{not json").unwrap_err(),
            "Invalid provider response."
        );
        let secret = "sk_secret_deepseek_12345";
        let leaky = format!(r#"{{"error":"invalid key {secret}"}}"#);
        let rate_err = parse_api_response(429, leaky.as_bytes()).unwrap_err();
        assert_eq!(rate_err, "Provider rate limit reached.");
        assert!(!rate_err.contains(secret));
        let auth_err = parse_api_response(401, leaky.as_bytes()).unwrap_err();
        assert!(auth_err.contains("API access denied"));
        assert!(!auth_err.contains(secret));
        let server_err = parse_api_response(503, leaky.as_bytes()).unwrap_err();
        assert!(server_err.contains("HTTP 503"));
        assert!(!server_err.contains(secret));
    }

    #[test]
    fn glm_parser_handles_valid_clamping_missing_and_empty_lists() {
        let now = 1_700_000_000u64;
        let sample = json!({
            "data": {
                "limits": [
                    {
                        "type": "TOKENS_LIMIT",
                        "percentage": 135,
                        "nextResetTime": (now + 3 * 3600 + 40 * 60) * 1000
                    },
                    {
                        "type": "TIME_LIMIT",
                        "percentage": 22.4,
                        "nextResetTime": (now + 6 * 86_400 + 23 * 3600) * 1000
                    },
                    {
                        "type": "UNKNOWN_LIMIT",
                        "percentage": 50
                    },
                    {
                        "type": "CREDIT_LIMIT",
                        "percentage": 0
                    }
                ]
            }
        });
        let rows = parse_glm(&sample, now).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "Plan used");
        assert_eq!(rows[0].percent, Some(100));
        assert_eq!(rows[0].detail, "3h 40m");
        assert_eq!(rows[1].label, "Tools used");
        assert_eq!(rows[1].percent, Some(22));
        assert_eq!(rows[1].detail, "6d 23h");
        assert_eq!(rows[2].label, "Plan used");
        assert_eq!(rows[2].percent, Some(0));
        assert_eq!(rows[2].detail, "");

        assert!(parse_glm(&json!({ "data": { "limits": [] } }), now).is_err());
        assert!(parse_glm(&json!({}), now).is_err());
        assert!(
            parse_glm(
                &json!({ "data": { "limits": [{ "type": "TOKENS_LIMIT" }] } }),
                now
            )
            .is_err()
        );
    }

    #[test]
    fn overrides_parser_filters_invalid_rows_and_caps_at_three() {
        let sample = json!({
            Widget::CodexUsage.uri(): [
                { "label": " ", "value": "10%" },
                { "label": "5h used", "value": "20%", "percent": 20 },
                { "label": "7d used", "value": "30%", "detail": "6d 23h", "percent": 30 },
                { "label": "Extra 1", "value": "40%" },
                { "label": "Extra 2", "value": "50%" }
            ]
        });
        let rows = parse_overrides(&sample, Widget::CodexUsage).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].label, "5h used");
        assert_eq!(rows[1].detail, "6d 23h");

        assert!(
            parse_overrides(&json!({ Widget::CodexUsage.uri(): [] }), Widget::CodexUsage).is_none()
        );
        assert!(parse_overrides(&json!({}), Widget::CodexUsage).is_none());
    }

    #[test]
    fn ai_limits_supports_multiple_providers_and_filtering() {
        assert_eq!(normalize_providers(&[]), AiProvider::DEFAULT.to_vec());
        assert_eq!(
            normalize_providers(&[AiProvider::Gemini, AiProvider::Claude, AiProvider::Gemini]),
            vec![AiProvider::Gemini, AiProvider::Claude]
        );

        assert_eq!(
            ai_limits_dashboard(&[AiProvider::Gemini]),
            "https://aistudio.google.com/usage"
        );
        assert_eq!(
            ai_limits_dashboard(&[AiProvider::Claude]),
            "https://claude.ai/settings/usage"
        );
        assert_eq!(
            ai_limits_dashboard(&[AiProvider::Codex]),
            "https://chatgpt.com/codex/settings/usage"
        );
        assert_eq!(ai_limits_dashboard(&[]), "https://claude.ai/settings/usage");

        let all = compose_ai_limits(&AiProvider::DEFAULT, |widget| match widget {
            Widget::ClaudePlanUsage => {
                Some(Metric::with_percent("5h used", "30%".into(), "2h", 30))
            }
            Widget::CodexUsage => Some(Metric::with_percent("5h used", "45%".into(), "1h", 45)),
            Widget::GeminiUsage => Some(Metric::new("CLI tokens", "1.5K".into(), "Latest session")),
            _ => None,
        })
        .unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].label, "Claude 5h used");
        assert_eq!(all[1].label, "Codex 5h used");
        assert_eq!(all[2].label, "Gemini CLI tokens");
        assert_eq!(all[2].percent, None);

        let filtered =
            compose_ai_limits(
                &[AiProvider::Claude, AiProvider::Gemini],
                |widget| match widget {
                    Widget::ClaudePlanUsage => {
                        Some(Metric::with_percent("Claude 5h", "12%".into(), "4h", 12))
                    }
                    Widget::CodexUsage => {
                        Some(Metric::with_percent("5h used", "90%".into(), "1h", 90))
                    }
                    Widget::GeminiUsage => {
                        Some(Metric::new("CLI tokens", "2K".into(), "Latest session"))
                    }
                    _ => None,
                },
            )
            .unwrap();
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].label, "Claude 5h");
        assert_eq!(filtered[1].label, "Gemini CLI tokens");

        let partial = compose_ai_limits(&AiProvider::DEFAULT, |widget| match widget {
            Widget::GeminiUsage => Some(Metric::new("CLI tokens", "500".into(), "Latest session")),
            _ => None,
        })
        .unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].label, "Gemini CLI tokens");

        assert_eq!(
            compose_ai_limits(&[AiProvider::Gemini], |_| None).unwrap_err(),
            "Use Gemini CLI."
        );
        assert_eq!(
            compose_ai_limits(&[AiProvider::Claude, AiProvider::Codex], |_| None).unwrap_err(),
            "Connect Claude Code or run a Codex turn."
        );
        assert_eq!(
            compose_ai_limits(&AiProvider::DEFAULT, |_| None).unwrap_err(),
            "Connect Claude Code, run a Codex turn, or use Gemini CLI."
        );
    }

    #[test]
    #[ignore = "requires a recent signed-in Codex session"]
    fn reads_saved_codex_limits() {
        let rows = codex().unwrap();
        assert!(rows.iter().any(|row| row.percent.is_some()));
    }
}
