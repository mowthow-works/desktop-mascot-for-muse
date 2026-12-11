use crate::provider::{ProviderId, ProviderSpec};
use crate::safety::ChallengeState;
use tauri::image::Image;

/// プロバイダ別バッジの種別（色だけに頼らず文字でも判別でき、各社ロゴは使用しない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayBadgeKind {
    Muse,
    Gemini,
    ChallengeWarning,
}

const BASE_ICON_SIZE: u32 = 128;
const BADGE_SIZE: u32 = 72;
const BADGE_BORDER_PX: u32 = 5;
const BADGE_PAD_PX: u32 = 6;
const BADGE_OUTER_RADIUS: i32 = 14;
const BADGE_INNER_RADIUS: i32 = 9;

// 配色（16px 表示でも色相が明確に分離し、警告赤と競合せず、各社ロゴ色を模倣しない）
const COLOR_WHITE: [u8; 4] = [255, 255, 255, 255];
const COLOR_MUSE_INDIGO: [u8; 4] = [55, 48, 163, 255]; // #3730A3
const COLOR_GEMINI_TEAL: [u8; 4] = [15, 118, 110, 255]; // #0F766E
const COLOR_ALERT_RED: [u8; 4] = [220, 38, 38, 255]; // #DC2626

/// 16px / 20px 縮小表示でも潰れずに判読できる 7x7 高視認グリフ（M）
const GLYPH_M_7X7: [&str; 7] = [
    "1100011",
    "1110111",
    "1101011",
    "1101011",
    "1100011",
    "1100011",
    "1100011",
];

/// 16px / 20px 縮小表示でも潰れずに判読できる 7x7 高視認グリフ（G）
const GLYPH_G_7X7: [&str; 7] = [
    "0111110",
    "1100000",
    "1100000",
    "1101111",
    "1100011",
    "1100011",
    "0111110",
];

/// チャレンジ停止警告用の高視認グリフ（!）: 中央 2 列幅＋明確な空白行で 16px でも鮮明
const GLYPH_BANG_6X7: [&str; 7] = [
    "001100",
    "001100",
    "001100",
    "001100",
    "000000",
    "001100",
    "001100",
];

/// 自動化由来（`origin == "automation"`）のチャレンジ停止状態かどうかを判定する。
/// 手動ログイン中の 2FA（`origin == "manual_login"`）では過度な警告を出さず通常プロバイダバッジを維持する。
pub fn is_automation_challenge_warning(state: &ChallengeState) -> bool {
    state.blocked && state.origin == "automation"
}

pub fn resolve_badge_kind(provider_id: ProviderId, automation_challenge_active: bool) -> TrayBadgeKind {
    if automation_challenge_active {
        TrayBadgeKind::ChallengeWarning
    } else {
        match provider_id {
            ProviderId::Muse => TrayBadgeKind::Muse,
            ProviderId::Gemini => TrayBadgeKind::Gemini,
        }
    }
}

pub fn format_tray_tooltip(spec: &ProviderSpec, automation_challenge_active: bool) -> String {
    if automation_challenge_active {
        format!("⚠ [要確認] {} — 確認画面を検知・自動連携停止中", spec.tray_tooltip)
    } else {
        spec.tray_tooltip.to_string()
    }
}

pub fn format_tray_menu_header(spec: &ProviderSpec, automation_challenge_active: bool) -> String {
    if automation_challenge_active {
        format!("⚠ [要確認] {}", spec.tray_tooltip)
    } else {
        spec.tray_tooltip.to_string()
    }
}

fn in_rounded_rect(px: i32, py: i32, rx: i32, ry: i32, rw: i32, rh: i32, radius: i32) -> bool {
    if px < rx || px >= rx + rw || py < ry || py >= ry + rh {
        return false;
    }
    let cx = if px < rx + radius {
        rx + radius
    } else if px >= rx + rw - radius {
        rx + rw - radius - 1
    } else {
        px
    };
    let cy = if py < ry + radius {
        ry + radius
    } else if py >= ry + rh - radius {
        ry + rh - radius - 1
    } else {
        py
    };
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= radius * radius
}

/// 共通マスコットアイコンの RGBA バッファに対し、プロバイダバッジまたは警告表示を合成する。
pub fn compose_tray_rgba(base_rgba: &[u8], width: u32, height: u32, kind: TrayBadgeKind) -> Vec<u8> {
    let mut out = base_rgba.to_vec();
    if width != BASE_ICON_SIZE || height != BASE_ICON_SIZE || out.len() != (width * height * 4) as usize {
        return out;
    }

    // 1. 警告時は外周の緑リングを警告赤（#DC2626）へ切り替え、マスコット赤枠と統一する
    if kind == TrayBadgeKind::ChallengeWarning {
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                let r = out[idx] as i32;
                let g = out[idx + 1] as i32;
                let b = out[idx + 2] as i32;
                let a = out[idx + 3];
                if a > 20 && (g - r) > 45 && (g - b) > 45 {
                    let dx = x as f32 - 63.5;
                    let dy = y as f32 - 63.5;
                    if dx * dx + dy * dy > 52.0 * 52.0 {
                        out[idx] = COLOR_ALERT_RED[0];
                        out[idx + 1] = COLOR_ALERT_RED[1];
                        out[idx + 2] = COLOR_ALERT_RED[2];
                    }
                }
            }
        }
    }

    // 2. 右下に白セパレータ枠＋濃色角丸バッジを合成
    let bx = (width - BADGE_SIZE) as i32;
    let by = (height - BADGE_SIZE) as i32;
    let bw = BADGE_SIZE as i32;
    let bh = BADGE_SIZE as i32;
    let border = BADGE_BORDER_PX as i32;

    let badge_bg = match kind {
        TrayBadgeKind::Muse => COLOR_MUSE_INDIGO,
        TrayBadgeKind::Gemini => COLOR_GEMINI_TEAL,
        TrayBadgeKind::ChallengeWarning => COLOR_ALERT_RED,
    };

    for y in by..(height as i32) {
        for x in bx..(width as i32) {
            if in_rounded_rect(x, y, bx, by, bw, bh, BADGE_OUTER_RADIUS) {
                let color = if in_rounded_rect(
                    x,
                    y,
                    bx + border,
                    by + border,
                    bw - 2 * border,
                    bh - 2 * border,
                    BADGE_INNER_RADIUS,
                ) {
                    badge_bg
                } else {
                    COLOR_WHITE
                };
                let idx = ((y as u32 * width + x as u32) * 4) as usize;
                out[idx..idx + 4].copy_from_slice(&color);
            }
        }
    }

    // 3. バッジ中央に高コントラスト白文字グリフ（M / G / !）を描画
    let ox = (bx + border + BADGE_PAD_PX as i32) as f32;
    let oy = (by + border + BADGE_PAD_PX as i32) as f32;
    let area = (BADGE_SIZE - 2 * (BADGE_BORDER_PX + BADGE_PAD_PX)) as f32;

    let (rows, cols): (&[&str], usize) = match kind {
        TrayBadgeKind::Muse => (&GLYPH_M_7X7, 7),
        TrayBadgeKind::Gemini => (&GLYPH_G_7X7, 7),
        TrayBadgeKind::ChallengeWarning => (&GLYPH_BANG_6X7, 6),
    };

    let cell_w = area / cols as f32;
    let cell_h = area / rows.len() as f32;

    for (gy, row) in rows.iter().enumerate() {
        for (gx, ch) in row.bytes().enumerate() {
            if ch != b'1' {
                continue;
            }
            let x0 = (ox + gx as f32 * cell_w).round() as u32;
            let x1 = (ox + (gx + 1) as f32 * cell_w).round() as u32;
            let y0 = (oy + gy as f32 * cell_h).round() as u32;
            let y1 = (oy + (gy + 1) as f32 * cell_h).round() as u32;
            for py in y0..y1.min(height) {
                for px in x0..x1.min(width) {
                    let idx = ((py * width + px) * 4) as usize;
                    out[idx..idx + 4].copy_from_slice(&COLOR_WHITE);
                }
            }
        }
    }

    out
}

pub fn build_tray_icon(provider_id: ProviderId, automation_challenge_active: bool) -> Image<'static> {
    let base = tauri::include_image!("icons/128x128.png");
    let kind = resolve_badge_kind(provider_id, automation_challenge_active);
    let rgba = compose_tray_rgba(base.rgba(), base.width(), base.height(), kind);
    Image::new_owned(rgba, base.width(), base.height())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{GEMINI_PROVIDER, MUSE_PROVIDER};

    fn count_color_in_rect(
        rgba: &[u8],
        width: u32,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
        target: [u8; 4],
    ) -> usize {
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * width + x) * 4) as usize;
                if rgba[idx..idx + 4] == target {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn test_tray_icon_distinguishes_muse_gemini_and_warning_priority() {
        let base = tauri::include_image!("icons/128x128.png");
        assert_eq!(base.width(), BASE_ICON_SIZE);
        assert_eq!(base.height(), BASE_ICON_SIZE);

        let muse_img = build_tray_icon(ProviderId::Muse, false);
        let gemini_img = build_tray_icon(ProviderId::Gemini, false);
        let warn_muse_img = build_tray_icon(ProviderId::Muse, true);
        let warn_gemini_img = build_tray_icon(ProviderId::Gemini, true);

        // 1. 全アイコンが 128x128 RGBA で正常生成されること
        for img in [&muse_img, &gemini_img, &warn_muse_img, &warn_gemini_img] {
            assert_eq!(img.width(), BASE_ICON_SIZE);
            assert_eq!(img.height(), BASE_ICON_SIZE);
            assert_eq!(img.rgba().len(), (BASE_ICON_SIZE * BASE_ICON_SIZE * 4) as usize);
        }

        // 2. Muse / Gemini の左上領域（マスコット本体）は共通土台のまま不変であること
        for y in 0..56 {
            for x in 0..56 {
                let idx = ((y * BASE_ICON_SIZE + x) * 4) as usize;
                assert_eq!(&muse_img.rgba()[idx..idx + 4], &base.rgba()[idx..idx + 4]);
                assert_eq!(&gemini_img.rgba()[idx..idx + 4], &base.rgba()[idx..idx + 4]);
            }
        }

        // 3. 右下バッジ領域で Muse (Indigo + M) と Gemini (Teal + G) が明確に区別されること
        assert_ne!(muse_img.rgba(), gemini_img.rgba());
        assert!(count_color_in_rect(muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_MUSE_INDIGO) > 1000);
        assert_eq!(count_color_in_rect(muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_GEMINI_TEAL), 0);
        assert!(count_color_in_rect(muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_WHITE) > 1000);

        assert!(count_color_in_rect(gemini_img.rgba(), 128, 56, 56, 128, 128, COLOR_GEMINI_TEAL) > 1000);
        assert_eq!(count_color_in_rect(gemini_img.rgba(), 128, 56, 56, 128, 128, COLOR_MUSE_INDIGO), 0);
        assert!(count_color_in_rect(gemini_img.rgba(), 128, 56, 56, 128, 128, COLOR_WHITE) > 1000);

        // 4. チャレンジ警告時はプロバイダバッジを赤警告(!)＋赤リングで上書きし競合させないこと
        assert_eq!(warn_muse_img.rgba(), warn_gemini_img.rgba());
        assert!(count_color_in_rect(warn_muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_ALERT_RED) > 1000);
        assert_eq!(count_color_in_rect(warn_muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_MUSE_INDIGO), 0);
        assert_eq!(count_color_in_rect(warn_muse_img.rgba(), 128, 56, 56, 128, 128, COLOR_GEMINI_TEAL), 0);
        // 外周リング（左上象限の外縁）にも赤が適用されていること
        assert!(count_color_in_rect(warn_muse_img.rgba(), 128, 0, 0, 56, 56, COLOR_ALERT_RED) > 100);
    }

    #[test]
    fn test_tray_warning_scope_and_labels() {
        let normal = ChallengeState::default();
        assert!(!is_automation_challenge_warning(&normal));

        let manual_login = ChallengeState {
            blocked: true,
            origin: "manual_login".to_string(),
            kind: "mfa".to_string(),
            ..ChallengeState::default()
        };
        // manual_login 中は通常バッジ・通常ツールチップを維持（過度な赤警告を抑止）
        assert!(!is_automation_challenge_warning(&manual_login));

        let automation = ChallengeState {
            blocked: true,
            origin: "automation".to_string(),
            kind: "captcha".to_string(),
            ..ChallengeState::default()
        };
        assert!(is_automation_challenge_warning(&automation));

        assert_eq!(format_tray_tooltip(&MUSE_PROVIDER, false), "Desktop Mascot for Muse");
        assert_eq!(format_tray_tooltip(&GEMINI_PROVIDER, false), "Desktop Mascot for Gemini");
        assert!(format_tray_tooltip(&MUSE_PROVIDER, true).contains("Desktop Mascot for Muse"));
        assert!(format_tray_tooltip(&MUSE_PROVIDER, true).contains("要確認"));
        assert!(format_tray_tooltip(&GEMINI_PROVIDER, true).contains("Desktop Mascot for Gemini"));

        assert_eq!(format_tray_menu_header(&MUSE_PROVIDER, false), "Desktop Mascot for Muse");
        assert_eq!(format_tray_menu_header(&GEMINI_PROVIDER, false), "Desktop Mascot for Gemini");
        assert!(format_tray_menu_header(&GEMINI_PROVIDER, true).contains("要確認"));
        assert!(format_tray_menu_header(&GEMINI_PROVIDER, true).contains("Desktop Mascot for Gemini"));
    }
}
