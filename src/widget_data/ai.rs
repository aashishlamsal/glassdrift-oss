#[cfg(test)]
use crate::ai_usage::Metric;
use crate::{
    ai_usage,
    widget_data::{DataResult, WidgetData, local_override},
    widgets::Widget,
};
#[cfg(test)]
use serde_json::Value;

/// Fetches AI widget data using local `ai-usage.json` overrides first, then
/// `ai_usage::fetch_with_providers`. Never fabricates sample numbers when unavailable.
pub fn fetch_with_providers(widget: Widget, providers: &[ai_usage::AiProvider]) -> DataResult {
    if let Some(data) = local_override(widget) {
        return Ok(data);
    }
    let mut reports = ai_usage::fetch_with_providers(&[widget], providers);
    match reports.remove(&widget) {
        Some(Ok(rows)) if !rows.is_empty() => Ok(WidgetData::rows(rows)),
        Some(Err(message)) => Err(message),
        _ => Ok(WidgetData::connect(
            widget.name(),
            "Connect provider or configure local feed",
        )),
    }
}

/// Parses a local `ai-usage.json` override payload for any AI widget.
#[cfg(test)]
pub fn parse_ai_override(data: &Value, widget: Widget) -> DataResult {
    match ai_usage::parse_overrides(data, widget) {
        Some(rows) => Ok(WidgetData::rows(rows)),
        None => Ok(WidgetData::no_data(
            widget.name(),
            "Configure ai-usage.json or sign in",
        )),
    }
}

/// Formats an explicit unavailable/connect state for local-feed-only AI widgets.
#[cfg(test)]
pub fn local_feed_required(widget: Widget) -> WidgetData {
    WidgetData::rows(vec![Metric::new(
        widget.name(),
        "Connect".into(),
        "Add widget URI to ai-usage.json",
    )])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ai_override_parses_success_empty_and_caps_rows() {
        let payload = json!({
            Widget::CursorUsage.uri(): [
                {"label": "Included", "value": "42%", "percent": 42, "detail": "This cycle"},
                {"label": "On-demand", "value": "$3.20", "detail": "Month"}
            ]
        });
        let parsed = parse_ai_override(&payload, Widget::CursorUsage).unwrap();
        assert_eq!(parsed.rows.len(), 2);
        assert_eq!(parsed.rows[0].label, "Included");
        assert_eq!(parsed.rows[0].percent, Some(42));

        let empty = parse_ai_override(&json!({}), Widget::GrokUsage).unwrap();
        assert_eq!(empty.rows[0].value, "No data");

        let connect = local_feed_required(Widget::OpenCodePlanUsage);
        assert_eq!(connect.rows[0].value, "Connect");
    }

    #[test]
    fn ai_catalogue_contains_all_eleven_requested_widgets_plus_codex_extra() {
        let names: Vec<_> = Widget::ALL
            .iter()
            .filter(|w| w.category() == "AI")
            .map(|w| w.name())
            .collect();
        for required in [
            "AI Limits",
            "Claude Usage",
            "Claude Plan Usage",
            "ChatGPT Usage",
            "Gemini Usage",
            "Grok Usage",
            "DeepSeek Balance",
            "GLM Usage",
            "OpenCode Usage",
            "OpenCode Plan Usage",
            "Cursor Usage Preview",
        ] {
            assert!(names.contains(&required), "missing AI widget: {required}");
        }
        assert!(names.contains(&"Codex Limits"));
        assert_eq!(names.len(), 12);
    }
}
