//! Bounded, in-memory text clipboard history. Clipboard contents stay local and
//! are never written to GlassDrift settings or logs.

use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::core::w;

pub const UPDATE_MESSAGE: u32 = 0x031d;
pub const MAX_PINNED_CLIPS: usize = 10;
const MAX_BYTES: usize = 512 * 1024;

pub fn query(input: &str) -> Option<&str> {
    let input = input.trim_start();
    let prefix = input.get(..6)?;
    prefix
        .eq_ignore_ascii_case("clips:")
        .then_some(input[6..].trim_start())
}

/// Merges pinned snippets ahead of rolling clipboard history, deduplicated
/// and filtered by a case-insensitive substring query.
pub fn merge_clips(
    pinned: &[String],
    history: &std::collections::VecDeque<String>,
    needle: &str,
    limit: usize,
) -> Vec<(bool, String)> {
    let needle = needle.to_lowercase();
    let matches = |text: &str| needle.is_empty() || text.to_lowercase().contains(&needle);
    let mut out = Vec::new();
    for text in pinned {
        if matches(text) && !out.iter().any(|(_, existing)| existing == text) {
            out.push((true, text.clone()));
            if out.len() >= limit {
                return out;
            }
        }
    }
    for text in history {
        if matches(text) && !out.iter().any(|(_, existing)| existing == text) {
            out.push((false, text.clone()));
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

/// Toggles `text` in the pinned clipboard snippet list (bounded to `MAX_PINNED_CLIPS`).
/// Returns `true` if `text` is now pinned, `false` if unpinned.
#[allow(dead_code)]
pub fn toggle_pin(pinned: &mut Vec<String>, text: &str) -> bool {
    if let Some(pos) = pinned.iter().position(|item| item == text) {
        pinned.remove(pos);
        false
    } else {
        pinned.insert(0, text.to_owned());
        pinned.truncate(MAX_PINNED_CLIPS);
        true
    }
}

struct ClipboardGuard;
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn read_text(owner: HWND) -> Option<String> {
    unsafe {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(Some(owner)).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if !opened {
            return None;
        }
        // Verify that the clipboard has text before using it.
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
            let _ = CloseClipboard();
            return None;
        }
        let _guard = ClipboardGuard;

        // Respect the standard opt-out formats used by password managers and
        // apps that mark clipboard data as sensitive.
        let excluded = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if IsClipboardFormatAvailable(excluded).is_ok() {
            return None;
        }
        let include_format = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if IsClipboardFormatAvailable(include_format).is_ok() {
            let Ok(flag) = GetClipboardData(include_format) else {
                return None;
            };
            let block = HGLOBAL(flag.0);
            let len = GlobalSize(block);
            if len == 0 || len > 8 {
                return None;
            }
            let ptr = GlobalLock(block) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let include = std::slice::from_raw_parts(ptr, len).first().copied() == Some(1);
            let _ = GlobalUnlock(block);
            if !include {
                return None;
            }
        }
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
        let block = HGLOBAL(handle.0);
        let size = GlobalSize(block);
        if !(2..=MAX_BYTES).contains(&size) || !size.is_multiple_of(2) {
            return None;
        }
        let ptr = GlobalLock(block) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(ptr, size / 2);
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        let text = String::from_utf16_lossy(&units[..end]);
        let _ = GlobalUnlock(block);
        (!text.trim().is_empty() && text.chars().count() <= 100_000).then_some(text)
    }
}

pub fn write_text(owner: HWND, text: &str) -> bool {
    unsafe {
        let mut opened = false;
        for _ in 0..8 {
            if OpenClipboard(Some(owner)).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if !opened {
            return false;
        }
        let _guard = ClipboardGuard;
        if EmptyClipboard().is_err() {
            return false;
        }
        let bytes = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
            return false;
        };
        let ptr = GlobalLock(block) as *mut u8;
        if ptr.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(block);
        SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(block.0))).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::query;

    #[test]
    fn clipboard_scope_is_case_insensitive_and_strips_only_its_prefix() {
        assert_eq!(query("clips:"), Some(""));
        assert_eq!(query("ClIpS:  meeting notes"), Some("meeting notes"));
        assert_eq!(query("clips meeting"), None);
        assert_eq!(query("file:clips:"), None);
    }

    #[test]
    fn pinned_clips_stay_first_and_bounded() {
        use super::{merge_clips, toggle_pin};
        let mut pinned = Vec::new();
        assert!(toggle_pin(&mut pinned, "snippet A"));
        assert!(toggle_pin(&mut pinned, "snippet B"));
        let mut history = std::collections::VecDeque::new();
        history.push_front("snippet A".into());
        history.push_front("recent item".into());

        let merged = merge_clips(&pinned, &history, "", 9);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0], (true, "snippet B".into()));
        assert_eq!(merged[1], (true, "snippet A".into()));
        assert_eq!(merged[2], (false, "recent item".into()));

        assert!(!toggle_pin(&mut pinned, "snippet B"));
        assert_eq!(pinned, vec!["snippet A".to_string()]);
    }
}
