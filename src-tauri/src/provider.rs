use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    Muse,
    Gemini,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub supports_usage_limit: bool,
    pub supports_model_name_badge: bool,
    pub syncs_avatar_name_from_session: bool,
    pub supports_remote_avatar_video: bool,
    pub supports_custom_session_url: bool,
    pub supports_live_quotes: bool,
}

pub struct ProviderSpec {
    pub id: ProviderId,
    pub key: &'static str,
    pub display_name: &'static str,
    pub window_title: &'static str,
    pub settings_window_title: &'static str,
    pub session_window_title: &'static str,
    pub tray_tooltip: &'static str,
    pub default_avatar_name: &'static str,
    pub default_session_url: &'static str,
    pub browser_url: &'static str,
    pub default_hotkey: &'static str,
    pub default_mcp_port: u16,
    pub mcp_server_name: &'static str,
    pub mcp_tool_prefix: &'static str,
    pub legacy_data_dir_name: &'static str,
    pub allowed_domains: &'static [&'static str],
    pub allowed_exact_hosts: &'static [&'static str],
    pub bridge_adapter_js: &'static str,
    pub default_tts_voice: Option<&'static str>,
    pub default_tts_caption: Option<&'static str>,
    pub default_tts_speaker: Option<u32>,
    pub default_pos_offset_slots: i32,
    pub other_provider_key: &'static str,
    pub other_provider_label: &'static str,
    pub capabilities: ProviderCapabilities,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderInfoPayload {
    pub id: ProviderId,
    pub key: &'static str,
    pub display_name: &'static str,
    pub window_title: &'static str,
    pub settings_window_title: &'static str,
    pub default_avatar_name: &'static str,
    pub default_session_url: &'static str,
    pub default_hotkey: &'static str,
    pub default_mcp_port: u16,
    pub mcp_server_name: &'static str,
    pub mcp_tool_prefix: &'static str,
    pub default_tts_voice: Option<&'static str>,
    pub default_tts_caption: Option<&'static str>,
    pub default_tts_speaker: Option<u32>,
    pub other_provider_key: &'static str,
    pub other_provider_label: &'static str,
    pub capabilities: ProviderCapabilities,
}

pub static BRIDGE_CORE_JS: &str = include_str!("bridge_core.js");
static MUSE_ADAPTER_JS: &str = include_str!("adapters/muse_adapter.js");
static GEMINI_ADAPTER_JS: &str = include_str!("adapters/gemini_adapter.js");

pub static MUSE_PROVIDER: ProviderSpec = ProviderSpec {
    id: ProviderId::Muse,
    key: "muse",
    display_name: "Muse",
    window_title: "Desktop Mascot for PersonalAI (Muse)",
    settings_window_title: "Desktop Mascot for PersonalAI (Muse) - 設定",
    session_window_title: "Muse AI - Session",
    tray_tooltip: "Desktop Mascot for PersonalAI (Muse)",
    default_avatar_name: "ラッキー",
    default_session_url: "https://muse.ai/?__pwa=1",
    browser_url: "https://muse.ai",
    default_hotkey: "Ctrl+Shift+M",
    default_mcp_port: 18765,
    mcp_server_name: "desktop-mascot-for-muse",
    mcp_tool_prefix: "muse",
    legacy_data_dir_name: "works.mowthow.muse.gadgets",
    allowed_domains: &[
        "muse.ai",
        "meta.com",
        "facebook.com",
        "instagram.com",
        "messenger.com",
        "fbcdn.net",
    ],
    allowed_exact_hosts: &[
        "accounts.google.com",
        "appleid.apple.com",
        "login.microsoftonline.com",
        "login.live.com",
    ],
    bridge_adapter_js: MUSE_ADAPTER_JS,
    default_tts_voice: None,
    default_tts_caption: None,
    default_tts_speaker: None,
    default_pos_offset_slots: 0,
    other_provider_key: "gemini",
    other_provider_label: "Gemini",
    capabilities: ProviderCapabilities {
        supports_usage_limit: true,
        supports_model_name_badge: false,
        syncs_avatar_name_from_session: true,
        supports_remote_avatar_video: true,
        supports_custom_session_url: false,
        supports_live_quotes: true,
    },
};

pub static GEMINI_PROVIDER: ProviderSpec = ProviderSpec {
    id: ProviderId::Gemini,
    key: "gemini",
    display_name: "Gemini",
    window_title: "Desktop Mascot for PersonalAI (Gemini)",
    settings_window_title: "Desktop Mascot for PersonalAI (Gemini) - 設定",
    session_window_title: "Gemini - Session",
    tray_tooltip: "Desktop Mascot for PersonalAI (Gemini)",
    default_avatar_name: "Gemini",
    default_session_url: "https://gemini.google.com/app",
    browser_url: "https://gemini.google.com/app",
    default_hotkey: "Ctrl+Shift+G",
    default_mcp_port: 18766,
    mcp_server_name: "desktop-mascot-for-gemini",
    mcp_tool_prefix: "gemini",
    legacy_data_dir_name: "works.mowthow.gemini.gadgets",
    allowed_domains: &["gemini.google.com"],
    allowed_exact_hosts: &[
        "accounts.google.com",
        "myaccount.google.com",
        "consent.google.com",
        "accounts.youtube.com",
    ],
    bridge_adapter_js: GEMINI_ADAPTER_JS,
    default_tts_voice: None,
    default_tts_caption: None,
    default_tts_speaker: None,
    default_pos_offset_slots: 1,
    other_provider_key: "muse",
    other_provider_label: "Muse",
    capabilities: ProviderCapabilities {
        supports_usage_limit: false,
        supports_model_name_badge: true,
        syncs_avatar_name_from_session: false,
        supports_remote_avatar_video: false,
        supports_custom_session_url: true,
        supports_live_quotes: false,
    },
};

static ACTIVE_PROVIDER: OnceLock<ProviderId> = OnceLock::new();
static COMBINED_BRIDGE_JS: OnceLock<String> = OnceLock::new();

pub fn parse_provider_from_args<I>(args: I) -> Result<ProviderId, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        let lower = arg.trim().to_ascii_lowercase();
        if let Some(val) = lower.strip_prefix("--provider=") {
            return match val {
                "muse" => Ok(ProviderId::Muse),
                "gemini" => Ok(ProviderId::Gemini),
                other => Err(format!(
                    "未知のプロバイダ指定です: --provider={}（対応値: muse, gemini）",
                    other
                )),
            };
        } else if lower == "--provider" {
            let Some(next_val) = iter.next() else {
                return Err("プロバイダ名が指定されていません（例: --provider=muse または --provider=gemini）".to_string());
            };
            return match next_val.trim().to_ascii_lowercase().as_str() {
                "muse" => Ok(ProviderId::Muse),
                "gemini" => Ok(ProviderId::Gemini),
                other => Err(format!(
                    "未知のプロバイダ指定です: --provider {}（対応値: muse, gemini）",
                    other
                )),
            };
        }
    }
    Ok(ProviderId::Muse)
}

pub fn init_provider_from_cli() -> Result<&'static ProviderSpec, String> {
    let id = parse_provider_from_args(std::env::args().skip(1))?;
    let _ = ACTIVE_PROVIDER.set(id);
    Ok(current_provider())
}

pub fn current_provider() -> &'static ProviderSpec {
    match ACTIVE_PROVIDER.get().copied().unwrap_or(ProviderId::Muse) {
        ProviderId::Muse => &MUSE_PROVIDER,
        ProviderId::Gemini => &GEMINI_PROVIDER,
    }
}

pub fn combined_bridge_script() -> &'static str {
    COMBINED_BRIDGE_JS.get_or_init(|| {
        let spec = current_provider();
        format!("{}\n{}", BRIDGE_CORE_JS, spec.bridge_adapter_js)
    })
}

pub fn current_provider_info() -> ProviderInfoPayload {
    let spec = current_provider();
    ProviderInfoPayload {
        id: spec.id,
        key: spec.key,
        display_name: spec.display_name,
        window_title: spec.window_title,
        settings_window_title: spec.settings_window_title,
        default_avatar_name: spec.default_avatar_name,
        default_session_url: spec.default_session_url,
        default_hotkey: spec.default_hotkey,
        default_mcp_port: spec.default_mcp_port,
        mcp_server_name: spec.mcp_server_name,
        mcp_tool_prefix: spec.mcp_tool_prefix,
        default_tts_voice: spec.default_tts_voice,
        default_tts_caption: spec.default_tts_caption,
        default_tts_speaker: spec.default_tts_speaker,
        other_provider_key: spec.other_provider_key,
        other_provider_label: spec.other_provider_label,
        capabilities: spec.capabilities.clone(),
    }
}

fn is_domain_or_sub(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{}", domain))
}

pub fn is_allowed_host_for_spec(spec: &ProviderSpec, host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    if spec.allowed_exact_hosts.iter().any(|exact| h == *exact) {
        return true;
    }
    spec.allowed_domains
        .iter()
        .any(|dom| is_domain_or_sub(&h, dom))
}

/// ポータブルモード時のデータディレクトリ解決（読み取り互換のみ。既存データの移動・削除は一切行わない）。
///
/// 注意: NSIS インストーラ版では `.exe` 同階層にリソースとして `avatars/setting.json` が同梱されるため、
/// ポータブルモード判定には必ずポータブルマーカー（`portable`, `portable.txt`, `.portable`, `portable.flag`）
/// または明示的な `data/<provider_key>` ディレクトリの存在を要件とする。
///
/// 優先順位:
/// 1. ポータブルマーカーあり かつ Muse かつ `<exe_dir>/avatars` または `<exe_dir>/gadget_config.json` が直下に存在 → `<exe_dir>` 直下（旧ポータブル互換）
/// 2. ポータブルマーカーあり または `<exe_dir>/data/<provider_key>` が存在 → `<exe_dir>/data/<provider_key>`
/// 3. 上記いずれにも該当しない場合 → `None`（通常モード＝`%LOCALAPPDATA%\<legacy_data_dir_name>`）
pub fn resolve_portable_data_dir(exe_dir: &Path, spec: &ProviderSpec) -> Option<PathBuf> {
    let has_portable_marker = exe_dir.join("portable").exists()
        || exe_dir.join("portable.txt").exists()
        || exe_dir.join(".portable").exists()
        || exe_dir.join("portable.flag").exists();

    let provider_sub = exe_dir.join("data").join(spec.key);
    let has_provider_sub = provider_sub.is_dir();

    if !has_portable_marker && !has_provider_sub {
        return None;
    }

    if spec.id == ProviderId::Muse && has_portable_marker {
        let has_legacy_avatars = exe_dir.join("avatars").is_dir();
        let has_legacy_config = exe_dir.join("gadget_config.json").is_file();
        if has_legacy_avatars || has_legacy_config {
            return Some(exe_dir.to_path_buf());
        }
    }

    Some(provider_sub)
}

/// 通常モード／ポータブルモード統一のデータディレクトリ解決（純粋関数・テスト用）。
/// 既存ポータブル利用者への救済として、マーカー無しでも Muse かつ `<exe_dir>/gadget_config.json` が存在し、
/// かつ `%LOCALAPPDATA%\works.mowthow.muse.gadgets\gadget_config.json` が存在しない場合は旧ポータブル配置を維持する
/// （NSIS インストーラ同梱は `avatars/` のみで `gadget_config.json` を含まないため誤判定しない）。
pub fn resolve_provider_data_dir_from_base(
    local_app_data_root: &Path,
    exe_dir: Option<&Path>,
    spec: &ProviderSpec,
) -> PathBuf {
    let standard_dir = local_app_data_root.join(spec.legacy_data_dir_name);
    if let Some(ed) = exe_dir {
        if let Some(portable) = resolve_portable_data_dir(ed, spec) {
            return portable;
        }
        if spec.id == ProviderId::Muse
            && ed.join("gadget_config.json").is_file()
            && !standard_dir.join("gadget_config.json").is_file()
        {
            return ed.to_path_buf();
        }
    }
    standard_dir
}

/// 実行時プロバイダのデータディレクトリを返す。
/// 通常モードでは既存 Muse パス `%LOCALAPPDATA%\works.mowthow.muse.gadgets` を 100% 維持する。
pub fn resolve_provider_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let spec = current_provider();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let app_local = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Path error: {}", e))?;

    // Tauri の app_local_data_dir() は `%LOCALAPPDATA%\<identifier>` を返すため、
    // 親 (`%LOCALAPPDATA%`) に対して `spec.legacy_data_dir_name` を結合することで
    // 将来プロバイダ切替時にも独立した既存パスを厳密に解決できる。
    let base_root = app_local
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| app_local.clone());

    let dir = resolve_provider_data_dir_from_base(&base_root, exe_dir.as_deref(), spec);
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir)
}

pub fn resolve_provider_log_path(app: &AppHandle) -> Option<PathBuf> {
    resolve_provider_data_dir(app)
        .ok()
        .map(|d| d.join("logs").join("session_recovery.log"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("muse_provider_test_{}_{}", tag, Uuid::new_v4()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn test_parse_provider_from_args_defaults_and_variants() {
        assert_eq!(parse_provider_from_args(Vec::<String>::new()), Ok(ProviderId::Muse));
        assert_eq!(
            parse_provider_from_args(vec!["--provider=muse".to_string()]),
            Ok(ProviderId::Muse)
        );
        assert_eq!(
            parse_provider_from_args(vec!["--provider=gemini".to_string()]),
            Ok(ProviderId::Gemini)
        );
        assert_eq!(
            parse_provider_from_args(vec!["--provider".to_string(), "GEMINI".to_string()]),
            Ok(ProviderId::Gemini)
        );
        assert_eq!(
            parse_provider_from_args(vec!["--provider".to_string(), "MUSE".to_string()]),
            Ok(ProviderId::Muse)
        );
        assert_eq!(
            parse_provider_from_args(vec!["--autostart".to_string()]),
            Ok(ProviderId::Muse)
        );
        // 未知のプロバイダ指定や値欠落は黙って Muse を起動せず明示エラーとする
        assert!(parse_provider_from_args(vec!["--provider=gemni".to_string()]).is_err());
        assert!(parse_provider_from_args(vec!["--provider".to_string(), "unknown".to_string()]).is_err());
        assert!(parse_provider_from_args(vec!["--provider".to_string()]).is_err());
    }

    #[test]
    fn test_resolve_provider_data_dir_normal_and_portable_modes() {
        let local_root = temp_test_dir("localroot");

        // 1. 通常モード（NSIS インストール等で avatars/ 同梱されていてもポータブルマーカーがなければ通常モード維持）
        let exe_normal = temp_test_dir("exe_normal");
        fs::create_dir_all(exe_normal.join("avatars")).unwrap();
        let resolved_normal = resolve_provider_data_dir_from_base(
            &local_root,
            Some(&exe_normal),
            &MUSE_PROVIDER,
        );
        assert_eq!(resolved_normal, local_root.join("works.mowthow.muse.gadgets"));

        // 2. ポータブル旧配置（マーカー＋直下に avatars/ のみ存在）→ 直下優先（移動・削除しない）
        let exe_avatars = temp_test_dir("exe_avatars");
        fs::write(exe_avatars.join("portable.txt"), "").unwrap();
        fs::create_dir_all(exe_avatars.join("avatars")).unwrap();
        fs::create_dir_all(exe_avatars.join("data").join("muse")).unwrap();
        let resolved_avatars = resolve_provider_data_dir_from_base(
            &local_root,
            Some(&exe_avatars),
            &MUSE_PROVIDER,
        );
        assert_eq!(resolved_avatars, exe_avatars);
        assert!(exe_avatars.join("avatars").is_dir());

        // 3. ポータブル旧配置（マーカー＋直下に gadget_config.json のみ存在）→ 直下優先
        let exe_cfg = temp_test_dir("exe_cfg");
        fs::write(exe_cfg.join("portable"), "").unwrap();
        fs::write(exe_cfg.join("gadget_config.json"), "{}").unwrap();
        let resolved_cfg = resolve_provider_data_dir_from_base(
            &local_root,
            Some(&exe_cfg),
            &MUSE_PROVIDER,
        );
        assert_eq!(resolved_cfg, exe_cfg);

        // 4. ポータブル旧配置（マーカー＋avatars/ と gadget_config.json の両方存在）→ 直下優先
        let exe_both = temp_test_dir("exe_both");
        fs::write(exe_both.join(".portable"), "").unwrap();
        fs::create_dir_all(exe_both.join("avatars")).unwrap();
        fs::write(exe_both.join("gadget_config.json"), "{}").unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_both), &MUSE_PROVIDER),
            exe_both
        );

        // 5. 明示ポータブル（portable.flag のみ）→ data/muse
        let exe_flag = temp_test_dir("exe_flag");
        fs::write(exe_flag.join("portable.flag"), "").unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_flag), &MUSE_PROVIDER),
            exe_flag.join("data").join("muse")
        );

        // 6. マーカー無し既存ポータブル救済（直下に gadget_config.json あり & LOCALAPPDATA 側に無し）→ 直下を維持
        let exe_legacy_rescue = temp_test_dir("exe_legacy_rescue");
        fs::write(exe_legacy_rescue.join("gadget_config.json"), "{}").unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_legacy_rescue), &MUSE_PROVIDER),
            exe_legacy_rescue
        );

        // 7. LOCALAPPDATA 側に既存 gadget_config.json がある場合は通常モードを優先
        let standard_dir = local_root.join("works.mowthow.muse.gadgets");
        fs::create_dir_all(&standard_dir).unwrap();
        fs::write(standard_dir.join("gadget_config.json"), "{}").unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_legacy_rescue), &MUSE_PROVIDER),
            standard_dir
        );

        // 8. 存在しない・読めない exe_dir → 通常モードへ安全フォールバック
        let missing_exe = local_root.join("does_not_exist_dir");
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&missing_exe), &MUSE_PROVIDER),
            local_root.join("works.mowthow.muse.gadgets")
        );

        let _ = fs::remove_dir_all(&exe_legacy_rescue);

        let _ = fs::remove_dir_all(&local_root);
        let _ = fs::remove_dir_all(&exe_normal);
        let _ = fs::remove_dir_all(&exe_avatars);
        let _ = fs::remove_dir_all(&exe_cfg);
        let _ = fs::remove_dir_all(&exe_both);
        let _ = fs::remove_dir_all(&exe_flag);
    }

    #[test]
    fn test_is_allowed_host_for_muse_spec() {
        assert!(is_allowed_host_for_spec(&MUSE_PROVIDER, "muse.ai"));
        assert!(is_allowed_host_for_spec(&MUSE_PROVIDER, "sub.muse.ai"));
        assert!(is_allowed_host_for_spec(&MUSE_PROVIDER, "accounts.google.com"));
        assert!(is_allowed_host_for_spec(&MUSE_PROVIDER, "www.facebook.com"));
        assert!(!is_allowed_host_for_spec(&MUSE_PROVIDER, "example.com"));
        assert!(!is_allowed_host_for_spec(&MUSE_PROVIDER, "notmuse.ai"));
    }

    #[test]
    fn test_gemini_provider_spec_and_data_dir_isolation() {
        assert_eq!(GEMINI_PROVIDER.key, "gemini");
        assert_eq!(GEMINI_PROVIDER.default_mcp_port, 18766);
        assert_ne!(GEMINI_PROVIDER.default_mcp_port, MUSE_PROVIDER.default_mcp_port);
        assert_eq!(GEMINI_PROVIDER.default_hotkey, "Ctrl+Shift+G");
        assert_eq!(GEMINI_PROVIDER.mcp_tool_prefix, "gemini");
        assert_eq!(GEMINI_PROVIDER.legacy_data_dir_name, "works.mowthow.gemini.gadgets");
        assert!(!GEMINI_PROVIDER.capabilities.supports_usage_limit);
        assert!(GEMINI_PROVIDER.capabilities.supports_model_name_badge);
        assert!(!GEMINI_PROVIDER.capabilities.syncs_avatar_name_from_session);
        assert!(!GEMINI_PROVIDER.capabilities.supports_remote_avatar_video);
        assert!(GEMINI_PROVIDER.capabilities.supports_custom_session_url);
        assert!(!GEMINI_PROVIDER.capabilities.supports_live_quotes);
        assert!(GEMINI_PROVIDER.default_tts_voice.is_none());
        assert!(GEMINI_PROVIDER.default_tts_caption.is_none());
        assert!(GEMINI_PROVIDER.default_tts_speaker.is_none());

        assert!(is_allowed_host_for_spec(&GEMINI_PROVIDER, "gemini.google.com"));
        assert!(is_allowed_host_for_spec(&GEMINI_PROVIDER, "accounts.google.com"));
        assert!(is_allowed_host_for_spec(&GEMINI_PROVIDER, "myaccount.google.com"));
        assert!(is_allowed_host_for_spec(&GEMINI_PROVIDER, "consent.google.com"));
        assert!(is_allowed_host_for_spec(&GEMINI_PROVIDER, "accounts.youtube.com"));
        // 許可ホストは完全一致であり、サフィックス偽装・プレフィックス偽装を通さないこと
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "myaccount.google.com.evil.example"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "evil-myaccount.google.com"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "sub.myaccount.google.com"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "consent.google.com.evil.example"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "accounts.youtube.com.evil.example"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "accounts.google.com.evil.example"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "www.google.com"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "muse.ai"));
        assert!(!is_allowed_host_for_spec(&GEMINI_PROVIDER, "example.com"));

        let local_root = temp_test_dir("gemini_localroot");
        let exe_normal = temp_test_dir("gemini_exe_normal");
        fs::create_dir_all(exe_normal.join("avatars")).unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_normal), &GEMINI_PROVIDER),
            local_root.join("works.mowthow.gemini.gadgets")
        );

        let exe_portable = temp_test_dir("gemini_exe_portable");
        fs::write(exe_portable.join("portable.flag"), "").unwrap();
        assert_eq!(
            resolve_provider_data_dir_from_base(&local_root, Some(&exe_portable), &GEMINI_PROVIDER),
            exe_portable.join("data").join("gemini")
        );

        let _ = fs::remove_dir_all(&local_root);
        let _ = fs::remove_dir_all(&exe_normal);
        let _ = fs::remove_dir_all(&exe_portable);
    }
}
