//! Encrypted per-user credential storage (`%LOCALAPPDATA%\GlassDrift OSS\credentials.json`)
//! backed by Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`), plus the
//! service table used by the in-app Connect UI.

use crate::{agenda, wide, widgets::Widget};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::PCWSTR;

pub const CONNECT_MESSAGE: &str = "Right-click and choose Connect";
const MAX_VALUE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub var: &'static str,
    pub label: &'static str,
    pub secret: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: &'static str,
    pub fields: &'static [Field],
    pub help: &'static str,
}

static CACHE: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

/// Validates a credential value: 1 to 4096 printable ASCII non-whitespace bytes
/// so no CR, LF, NUL, or space can reach an HTTP header.
pub fn is_valid(value: &str) -> bool {
    (1..=MAX_VALUE_BYTES).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
}

fn validate(value: &str) -> Result<(), String> {
    if is_valid(value) {
        Ok(())
    } else {
        Err("Value must be 1–4096 printable ASCII characters with no spaces.".into())
    }
}

/// Returns the credential for `names`: the first valid environment variable wins,
/// otherwise the DPAPI-saved value keyed by `names[0]`.
pub fn get(names: &[&str]) -> Option<String> {
    for name in names {
        if let Ok(value) = std::env::var(name)
            && is_valid(&value)
        {
            return Some(value);
        }
    }
    let key = *names.first()?;
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = guard.get_or_insert_with(load_default);
    map.get(key).filter(|v| is_valid(v)).cloned()
}

/// Saves or removes (`None`) a credential in `%LOCALAPPDATA%\GlassDrift OSS\credentials.json`.
pub fn set(name: &str, value: Option<&str>) -> Result<(), String> {
    if !is_valid(name) {
        return Err("Invalid credential name.".into());
    }
    if let Some(val) = value {
        validate(val)?;
    }
    let path = store_path()?;
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = guard.get_or_insert_with(load_default);
    let mut updated = map.clone();
    match value {
        Some(val) => {
            updated.insert(name.to_owned(), val.to_owned());
        }
        None => {
            updated.remove(name);
        }
    }
    save_to_path(&path, &updated)?;
    *map = updated;
    Ok(())
}

/// Returns true if a value for `name` is saved in `credentials.json`.
pub fn saved(name: &str) -> bool {
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = guard.get_or_insert_with(load_default);
    map.contains_key(name)
}

/// True when any field of `service` is saved in `credentials.json`.
pub fn has_saved(service: &Service) -> bool {
    service.fields.iter().any(|field| saved(field.var))
}

/// True when any field of `service` is available via environment or saved credentials.
pub fn has_any(service: &Service) -> bool {
    service
        .fields
        .iter()
        .any(|field| get(&[field.var]).is_some())
}

fn store_path() -> Result<PathBuf, String> {
    let local_data = std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .ok_or("Windows did not provide a local app data directory.")?;
    Ok(PathBuf::from(local_data)
        .join(crate::DATA_DIR)
        .join("credentials.json"))
}

fn load_default() -> BTreeMap<String, String> {
    store_path()
        .ok()
        .map(|path| load_from_path(&path))
        .unwrap_or_default()
}

fn load_from_path(path: &Path) -> BTreeMap<String, String> {
    let Ok(bytes) = fs::read(path) else {
        return BTreeMap::new();
    };
    let Ok(encoded) = serde_json::from_slice::<BTreeMap<String, String>>(&bytes) else {
        return BTreeMap::new();
    };
    let mut decrypted = BTreeMap::new();
    for (name, hex_blob) in encoded {
        if !is_valid(&name) {
            continue;
        }
        let Some(cipher) = decode_hex(&hex_blob) else {
            continue;
        };
        let Some(plain) = agenda::protect(&cipher, true) else {
            continue;
        };
        if let Ok(value) = String::from_utf8(plain)
            && is_valid(&value)
        {
            decrypted.insert(name, value);
        }
    }
    decrypted
}

fn save_to_path(path: &Path, map: &BTreeMap<String, String>) -> Result<(), String> {
    let mut encoded = BTreeMap::new();
    for (name, value) in map {
        let cipher = agenda::protect(value.as_bytes(), false)
            .ok_or("Windows could not protect the credential.")?;
        encoded.insert(name.clone(), encode_hex(&cipher));
    }
    let json =
        serde_json::to_vec_pretty(&encoded).map_err(|_| "Could not encode credentials file.")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| "Could not create GlassDrift data folder.")?;
    }
    let temp = path.with_extension("json.tmp");
    let write_result = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(&json)?;
            file.sync_all()
        });
    if write_result.is_err() {
        let _ = fs::remove_file(&temp);
        return Err("Could not save credentials.".into());
    }
    let from = wide(&temp.to_string_lossy());
    let to = wide(&path.to_string_lossy());
    let moved = unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved.is_err() {
        let _ = fs::remove_file(&temp);
        return Err("Could not replace credentials file.".into());
    }
    Ok(())
}

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(pairs.len());
    for &[hi, lo] in pairs {
        let hi = hex_nibble(hi)?;
        let lo = hex_nibble(lo)?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

static STRIPE: Service = Service {
    name: "Stripe",
    fields: &[Field {
        var: "GLASSDRIFT_STRIPE_API_KEY",
        label: "Stripe restricted API key",
        secret: true,
    }],
    help: "Create a read-only key in Stripe Dashboard -> Developers -> API keys.",
};

static POLAR: Service = Service {
    name: "Polar",
    fields: &[Field {
        var: "GLASSDRIFT_POLAR_TOKEN",
        label: "Polar access token",
        secret: true,
    }],
    help: "Create an organization access token in Polar Settings -> Developers.",
};

static DODO: Service = Service {
    name: "Dodo Payments",
    fields: &[Field {
        var: "GLASSDRIFT_DODO_API_KEY",
        label: "Dodo Payments API key",
        secret: true,
    }],
    help: "Copy your live API key from Dodo Payments -> Developer -> API Keys.",
};

static SHOPIFY: Service = Service {
    name: "Shopify",
    fields: &[
        Field {
            var: "GLASSDRIFT_SHOPIFY_DOMAIN",
            label: "Shop domain (example.myshopify.com)",
            secret: false,
        },
        Field {
            var: "GLASSDRIFT_SHOPIFY_ACCESS_TOKEN",
            label: "Shopify Admin API access token",
            secret: true,
        },
    ],
    help: "Use your myshopify.com domain and a custom app Admin API token with read_orders.",
};

static LEMON_SQUEEZY: Service = Service {
    name: "Lemon Squeezy",
    fields: &[Field {
        var: "GLASSDRIFT_LEMONSQUEEZY_API_KEY",
        label: "Lemon Squeezy API key",
        secret: true,
    }],
    help: "Generate an API key in Lemon Squeezy -> Settings -> API.",
};

static PADDLE: Service = Service {
    name: "Paddle",
    fields: &[Field {
        var: "GLASSDRIFT_PADDLE_API_KEY",
        label: "Paddle Billing API key",
        secret: true,
    }],
    help: "Create a read-only key in Paddle -> Developer Tools -> Authentication.",
};

static GUMROAD: Service = Service {
    name: "Gumroad",
    fields: &[Field {
        var: "GLASSDRIFT_GUMROAD_ACCESS_TOKEN",
        label: "Gumroad access token",
        secret: true,
    }],
    help: "Create an application token in Gumroad -> Settings -> Advanced.",
};

static SEARCH_CONSOLE: Service = Service {
    name: "Search Console",
    fields: &[
        Field {
            var: "GLASSDRIFT_GSC_ACCESS_TOKEN",
            label: "Google OAuth bearer token",
            secret: true,
        },
        Field {
            var: "GLASSDRIFT_GSC_SITE_URL",
            label: "Verified property URL (e.g. https://example.com/)",
            secret: false,
        },
    ],
    help: "Requires a Google OAuth 2.0 token with webmasters.readonly scope.",
};

static DATAFAST: Service = Service {
    name: "DataFast",
    fields: &[Field {
        var: "GLASSDRIFT_DATAFAST_API_KEY",
        label: "DataFast API key",
        secret: true,
    }],
    help: "Copy your API key from DataFast -> Website Settings -> API.",
};

static PLAUSIBLE: Service = Service {
    name: "Plausible",
    fields: &[
        Field {
            var: "GLASSDRIFT_PLAUSIBLE_API_KEY",
            label: "Plausible Stats API key",
            secret: true,
        },
        Field {
            var: "GLASSDRIFT_PLAUSIBLE_SITE_ID",
            label: "Site domain (e.g. example.com)",
            secret: false,
        },
    ],
    help: "Create a Stats API key in Plausible -> Account Settings -> API Keys.",
};

static DUB: Service = Service {
    name: "Dub",
    fields: &[Field {
        var: "GLASSDRIFT_DUB_API_KEY",
        label: "Dub API key",
        secret: true,
    }],
    help: "Create a workspace API key in Dub -> Settings -> Tokens.",
};

static RESEND: Service = Service {
    name: "Resend",
    fields: &[Field {
        var: "GLASSDRIFT_RESEND_API_KEY",
        label: "Resend API key",
        secret: true,
    }],
    help: "Create an API key in Resend -> API Keys.",
};

static LINEAR: Service = Service {
    name: "Linear",
    fields: &[Field {
        var: "GLASSDRIFT_LINEAR_API_KEY",
        label: "Linear personal API key",
        secret: true,
    }],
    help: "Create a personal API key in Linear -> Settings -> Security & access.",
};

static SUPABASE: Service = Service {
    name: "Supabase",
    fields: &[Field {
        var: "GLASSDRIFT_SUPABASE_ACCESS_TOKEN",
        label: "Supabase personal access token",
        secret: true,
    }],
    help: "Generate a token in Supabase -> Account -> Access Tokens.",
};

static LEETCODE: Service = Service {
    name: "LeetCode",
    fields: &[Field {
        var: "GLASSDRIFT_LEETCODE_USERNAME",
        label: "LeetCode username",
        secret: false,
    }],
    help: "Enter your public LeetCode handle (no API key required).",
};

static DEEPSEEK: Service = Service {
    name: "DeepSeek",
    fields: &[Field {
        var: "GLASSDRIFT_DEEPSEEK_API_KEY",
        label: "DeepSeek API key",
        secret: true,
    }],
    help: "Create an API key at platform.deepseek.com -> API keys.",
};

static GLM: Service = Service {
    name: "GLM (Z.ai)",
    fields: &[Field {
        var: "GLASSDRIFT_ZAI_API_KEY",
        label: "Z.ai API key",
        secret: true,
    }],
    help: "Copy your Z.ai Coding Plan API key from bigmodel.cn / z.ai.",
};

static INSTAGRAM: Service = Service {
    name: "Instagram",
    fields: &[
        Field {
            var: "GLASSDRIFT_INSTAGRAM_ACCOUNT_ID",
            label: "Numeric Instagram Business Account ID",
            secret: false,
        },
        Field {
            var: "GLASSDRIFT_INSTAGRAM_TOKEN",
            label: "Meta Graph API access token",
            secret: true,
        },
    ],
    help: "Requires an Instagram Business or Creator account ID and Meta Graph token.",
};

static FACEBOOK: Service = Service {
    name: "Facebook",
    fields: &[Field {
        var: "GLASSDRIFT_FACEBOOK_TOKEN",
        label: "Meta Graph API access token",
        secret: true,
    }],
    help: "Provide a Meta Graph token with Page read access.",
};

static YOUTUBE: Service = Service {
    name: "YouTube",
    fields: &[Field {
        var: "GLASSDRIFT_YOUTUBE_API_KEY",
        label: "YouTube Data API v3 key",
        secret: true,
    }],
    help: "Create an API key in Google Cloud with YouTube Data API v3 enabled.",
};

static X: Service = Service {
    name: "X",
    fields: &[Field {
        var: "GLASSDRIFT_X_BEARER_TOKEN",
        label: "X API v2 bearer token",
        secret: true,
    }],
    help: "Copy your App-only Bearer Token from the X Developer Portal.",
};

static GITHUB: Service = Service {
    name: "GitHub",
    fields: &[Field {
        var: "GLASSDRIFT_GITHUB_TOKEN",
        label: "GitHub personal access token",
        secret: true,
    }],
    help: "Classic token with notifications scope (required for Inbox; optional for Overview).",
};

static PIXABAY: Service = Service {
    name: "Pixabay",
    fields: &[Field {
        var: "GLASSDRIFT_PIXABAY_API_KEY",
        label: "Pixabay API key",
        secret: true,
    }],
    help: "Get a free API key after logging in at https://pixabay.com/api/docs/.",
};

/// Returns the credential service definition for widgets that accept API keys or handles.
pub fn service(widget: Widget) -> Option<&'static Service> {
    Some(match widget {
        Widget::Stripe | Widget::StripeChart => &STRIPE,
        Widget::Polar | Widget::PolarChart => &POLAR,
        Widget::DodoPayments | Widget::DodoChart => &DODO,
        Widget::Shopify | Widget::ShopifyChart => &SHOPIFY,
        Widget::LemonSqueezy | Widget::LemonSqueezyChart => &LEMON_SQUEEZY,
        Widget::Paddle | Widget::PaddleChart => &PADDLE,
        Widget::Gumroad | Widget::GumroadChart => &GUMROAD,
        Widget::SearchConsole => &SEARCH_CONSOLE,
        Widget::DataFastChart => &DATAFAST,
        Widget::Plausible => &PLAUSIBLE,
        Widget::Dub => &DUB,
        Widget::Resend => &RESEND,
        Widget::Linear => &LINEAR,
        Widget::Supabase => &SUPABASE,
        Widget::LeetCodeStats => &LEETCODE,
        Widget::DeepSeekBalance => &DEEPSEEK,
        Widget::GlmUsage => &GLM,
        Widget::Instagram => &INSTAGRAM,
        Widget::Facebook => &FACEBOOK,
        Widget::YouTube => &YOUTUBE,
        Widget::XFollowers => &X,
        Widget::GitHubActivity
        | Widget::GitHubContributions
        | Widget::GitHubNotifications
        | Widget::GitHubOverview => &GITHUB,
        Widget::WallpaperGallery => &PIXABAY,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips_and_rejects_malformed_input() {
        let all_bytes: Vec<u8> = (0u8..=255).collect();
        let encoded = encode_hex(&all_bytes);
        assert_eq!(decode_hex(&encoded), Some(all_bytes));
        assert_eq!(decode_hex(""), Some(Vec::new()));
        assert_eq!(decode_hex("0aFF"), Some(vec![0x0a, 0xff]));
        assert_eq!(decode_hex("abc"), None);
        assert_eq!(decode_hex("zz"), None);
    }

    #[test]
    fn validator_rejects_header_injection_and_length_extremes() {
        assert!(is_valid("sk_test_123456"));
        assert!(is_valid(&"a".repeat(MAX_VALUE_BYTES)));

        for bad in [
            "",
            "has space",
            "line1\r\nX-Injected: 1",
            "line1\nline2",
            "line1\rline2",
            "tab\there",
            "null\0byte",
            "non-ascii-é",
        ] {
            assert!(!is_valid(bad), "expected invalid: {bad:?}");
            let err = validate(bad).unwrap_err();
            if !bad.is_empty() {
                assert!(!err.contains(bad), "error leaked rejected value");
            }
        }
        assert!(!is_valid(&"a".repeat(MAX_VALUE_BYTES + 1)));
    }

    #[test]
    fn every_service_var_starts_with_glassdrift_and_has_fields() {
        let mut count = 0usize;
        for widget in Widget::ALL {
            if let Some(svc) = service(widget) {
                count += 1;
                assert!(!svc.name.is_empty());
                assert!(!svc.help.is_empty());
                assert!(!svc.fields.is_empty());
                for field in svc.fields {
                    assert!(
                        field.var.starts_with("GLASSDRIFT_"),
                        "service {} var {} must start with GLASSDRIFT_",
                        svc.name,
                        field.var
                    );
                    assert!(!field.label.is_empty());
                }
            }
        }
        assert!(count >= 30);
    }

    #[test]
    fn missing_credential_returns_connect_message() {
        let missing = "GLASSDRIFT_TEST_DEFINITELY_UNSET_KEY_9F3A";
        let err = crate::widget_data::env_credential(&[missing]).unwrap_err();
        assert_eq!(err, CONNECT_MESSAGE);
        assert!(err.contains("Connect"));
    }

    #[test]
    fn dpapi_store_round_trips_and_never_writes_plaintext() {
        let dir = std::env::temp_dir().join(format!("glassdrift-cred-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("credentials.json");
        let secret = "sk_live_never_plaintext_987654";

        let mut map = BTreeMap::new();
        map.insert("GLASSDRIFT_STRIPE_API_KEY".into(), secret.into());
        save_to_path(&path, &map).unwrap();

        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(
            !on_disk.contains(secret),
            "credentials.json must never contain plaintext secrets"
        );

        let loaded = load_from_path(&path);
        assert_eq!(
            loaded.get("GLASSDRIFT_STRIPE_API_KEY").map(String::as_str),
            Some(secret)
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
