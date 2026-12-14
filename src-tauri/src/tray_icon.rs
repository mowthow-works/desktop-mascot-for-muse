use crate::provider::{ProviderId, ProviderSpec};
use crate::safety::ChallengeState;
use tauri::image::Image;

/// プロバイダ別バッジの種別（右上円バッジ方式・Issue #103）。
/// 各社ロゴの複製は行わず、色とモチーフのオマージュおよび警告優先表示を純粋 Rust RGBA 合成で生成する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayBadgeKind {
    Muse,
    Gemini,
    ChallengeWarning,
}

const ICON_SIZE: u32 = 128;
const ICON_SIZE_F: f32 = 128.0;

// ベースマスコット配置: キャンバスの約 94% に縮小し、左下へ約 3.5% ずらして（中心 ≈ 46.5%, 53.5%）バッジ占有率を上げる
const BASE_SCALE: f32 = 0.94;
const BASE_OFFSET_X: f32 = -0.17; // 中心 = (59.52, 68.48) = (46.5%, 53.5%)、緑リング左端 2.2px / 下端 125.8px で欠けなし
const BASE_OFFSET_Y: f32 = 8.79;

// ベースアイコン（128x128）の緑リング実測値（中心 63.5, 内半径 56.0, 外半径 61.0）の 94% スケール値
const SCALED_RING_CX: f32 = BASE_OFFSET_X + 63.5 * BASE_SCALE;
const SCALED_RING_CY: f32 = BASE_OFFSET_Y + 63.5 * BASE_SCALE;
const WARN_RING_INNER_R: f32 = 56.0 * BASE_SCALE - 0.8;
const WARN_RING_OUTER_R: f32 = 61.0 * BASE_SCALE + 0.8;

// 右上円バッジ仕様（Issue #103 微調整: 31% 大型バッジ＋太輪郭 2% で合体版のまま高判別性を確保）:
// 中心 (68.5%, 31.5%)、半径 31.0% → 上端 0.64px >= 0、右端 127.36px <= 128（キャンバスはみ出しゼロ）
const BADGE_CX: f32 = ICON_SIZE_F * 0.685; // 87.68
const BADGE_CY: f32 = ICON_SIZE_F * 0.315; // 40.32
const BADGE_R: f32 = ICON_SIZE_F * 0.310; // 39.68
const BADGE_RIM_W: f32 = ICON_SIZE_F * 0.020; // 2.56px（アイコン幅の 2%）

// Muse 一筆書き白抜き M の線幅: 31% バッジに合わせて太め（アイコン幅の約 8.8%）
const MUSE_STROKE_HALF_W: f32 = ICON_SIZE_F * 0.088 * 0.5; // 5.63px

// Gemini 4方向スパークル半径: アイコン幅の約 26.0%（バッジいっぱいに広がるふっくらした 4 花弁）
const GEMINI_SPARKLE_R: f32 = ICON_SIZE_F * 0.260; // 33.28px

// 配色定数
const COLOR_WHITE: [f32; 3] = [255.0, 255.0, 255.0];
const COLOR_SHADOW: [f32; 3] = [15.0, 23.0, 42.0];
const COLOR_ALERT_RED: [f32; 3] = [220.0, 38.0, 38.0]; // #DC2626

// Muse グラデーション: 左 #0064E0 → 右 #8C52DC
const COLOR_MUSE_LEFT: [f32; 3] = [0.0, 100.0, 224.0];
const COLOR_MUSE_RIGHT: [f32; 3] = [140.0, 82.0, 220.0];

// Gemini 4方向スパークル角度グラデーション: 上赤・右青・下緑・左黄
const COLOR_GEMINI_TOP: [f32; 3] = [234.0, 67.0, 53.0]; // #EA4335
const COLOR_GEMINI_RIGHT: [f32; 3] = [66.0, 133.0, 244.0]; // #4285F4
const COLOR_GEMINI_BOTTOM: [f32; 3] = [52.0, 168.0, 83.0]; // #34A853
const COLOR_GEMINI_LEFT: [f32; 3] = [251.0, 188.0, 4.0]; // #FBBC04

/// 自動化由来（`origin != "manual_login"`）のチャレンジ停止状態かどうかを判定する（fail-closed）。
/// 手動ログイン中の 2FA（`origin == "manual_login"`）では過度な警告を出さず通常プロバイダバッジを維持する。
pub fn is_automation_challenge_warning(state: &ChallengeState) -> bool {
    state.blocked && state.origin != "manual_login"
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

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

#[inline]
fn blend_over(dst: &mut [f32; 4], src_rgb: [f32; 3], src_a: f32) {
    let sa = src_a.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let da = dst[3];
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        *dst = [0.0, 0.0, 0.0, 0.0];
        return;
    }
    dst[0] = (src_rgb[0] * sa + dst[0] * da * (1.0 - sa)) / out_a;
    dst[1] = (src_rgb[1] * sa + dst[1] * da * (1.0 - sa)) / out_a;
    dst[2] = (src_rgb[2] * sa + dst[2] * da * (1.0 - sa)) / out_a;
    dst[3] = out_a;
}

/// ベース RGBA 画像をバイリニア補間でサンプリングする（プレマルチプライド色空間で縁滲みを防止）。
fn sample_bilinear(rgba: &[u8], w: u32, h: u32, sx: f32, sy: f32) -> [f32; 4] {
    if sx < -0.5 || sy < -0.5 || sx > (w as f32 - 0.5) || sy > (h as f32 - 0.5) {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let fx = sx.floor();
    let fy = sy.floor();
    let tx = sx - fx;
    let ty = sy - fy;
    let x0 = fx as i32;
    let y0 = fy as i32;

    let fetch = |px: i32, py: i32| -> [f32; 4] {
        if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let idx = ((py as u32 * w + px as u32) * 4) as usize;
        let a = rgba[idx + 3] as f32 / 255.0;
        [
            rgba[idx] as f32 * a,
            rgba[idx + 1] as f32 * a,
            rgba[idx + 2] as f32 * a,
            a,
        ]
    };

    let c00 = fetch(x0, y0);
    let c10 = fetch(x0 + 1, y0);
    let c01 = fetch(x0, y0 + 1);
    let c11 = fetch(x0 + 1, y0 + 1);

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    let pr = c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11;
    let pg = c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11;
    let pb = c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11;
    let pa = c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11;

    if pa <= 1e-6 {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        [pr / pa, pg / pa, pb / pa, pa.clamp(0.0, 1.0)]
    }
}

/// Catmull-Rom スプライン補間（Muse の一筆書き M 経路生成用）。
fn eval_catmull_rom(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let t2 = t * t;
    let t3 = t2 * t;
    let calc = |v0: f32, v1: f32, v2: f32, v3: f32| -> f32 {
        0.5 * ((2.0 * v1)
            + (-v0 + v2) * t
            + (2.0 * v0 - 5.0 * v1 + 4.0 * v2 - v3) * t2
            + (-v0 + 3.0 * v1 - 3.0 * v2 + v3) * t3)
    };
    [
        calc(p0[0], p1[0], p2[0], p3[0]),
        calc(p0[1], p1[1], p2[1], p3[1]),
    ]
}

/// Muse の左山が少し高い流れる一筆書き白抜き M のポリライン点列を生成する。
fn build_muse_m_polyline() -> Vec<[f32; 2]> {
    // バッジ中心 (BADGE_CX, BADGE_CY)、半径 BADGE_R に対する正規化制御点（+y が下）
    // 参照画像どおり左山 (-0.36) が右山 (-0.28) より少し高く、太字でくっきり読める非対称 M
    let ctrl_norm: &[[f32; 2]] = &[
        [-0.40, 0.35],
        [-0.39, -0.04],
        [-0.31, -0.36],
        [-0.14, -0.21],
        [0.00, 0.03],
        [0.16, -0.19],
        [0.32, -0.28],
        [0.39, 0.02],
        [0.40, 0.35],
    ];

    let pts: Vec<[f32; 2]> = ctrl_norm
        .iter()
        .map(|p| [BADGE_CX + p[0] * BADGE_R, BADGE_CY + p[1] * BADGE_R])
        .collect();

    let mut out = Vec::with_capacity((pts.len() - 1) * 10 + 1);
    let n = pts.len();
    for i in 0..(n - 1) {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(n - 1)];
        let steps = 10;
        for s in 0..steps {
            let t = s as f32 / steps as f32;
            out.push(eval_catmull_rom(p0, p1, p2, p3, t));
        }
    }
    out.push(pts[n - 1]);
    out
}

#[inline]
fn dist_sq_point_to_segment(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let apx = px - a[0];
    let apy = py - a[1];
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq > 1e-6 {
        ((apx * abx + apy * aby) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = a[0] + abx * t;
    let cy = a[1] + aby * t;
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy
}

fn is_inside_muse_m(px: f32, py: f32, polyline: &[[f32; 2]]) -> bool {
    let thresh_sq = MUSE_STROKE_HALF_W * MUSE_STROKE_HALF_W;
    for w in polyline.windows(2) {
        if dist_sq_point_to_segment(px, py, w[0], w[1]) <= thresh_sq {
            return true;
        }
    }
    false
}

/// Gemini の 4 方向スパークル（太くふっくらした 4 花弁／凹型の星）の内外判定。
/// 半径 GEMINI_SPARKLE_R（アイコン幅の約 26.0%）でバッジいっぱいに上下左右へ広がる形状。
fn is_inside_gemini_sparkle(px: f32, py: f32) -> bool {
    let dx = px - BADGE_CX;
    let dy = py - BADGE_CY;
    let petal_len = GEMINI_SPARKLE_R; // ~33.28px

    let in_petal = |u: f32, v_abs: f32| -> bool {
        if u < 0.0 || u > petal_len {
            return false;
        }
        let t = u / petal_len;
        // 中心 (t=0) でくびれつつ、t≈0.60 で最大半幅 ~0.30R まで太くふっくらし、先端 (t=1) が滑らかな丸みになる花弁プロファイル
        let hw = petal_len * 0.49 * t.powf(0.60) * (1.0 - t.powf(2.4)).max(0.0).sqrt();
        v_abs <= hw
    };

    // 4 方向の花弁 + 中心の結合点（4弁の中央の隙間抜けを防止）
    let center_r = GEMINI_SPARKLE_R * 0.06;
    (dx * dx + dy * dy <= center_r * center_r)
        || in_petal(dx, dy.abs())
        || in_petal(-dx, dy.abs())
        || in_petal(dy, dx.abs())
        || in_petal(-dy, dx.abs())
}

/// Gemini スパークル用の角度グラデーション（上赤・右青・下緑・左黄）。
fn eval_gemini_angular_color(px: f32, py: f32) -> [f32; 3] {
    let dx = px - BADGE_CX;
    let dy = py - BADGE_CY;
    let angle = dy.atan2(dx); // -PI..PI (-PI/2=上, 0=右, +PI/2=下, ±PI=左)
    let half_pi = std::f32::consts::FRAC_PI_2;
    let pi = std::f32::consts::PI;

    let base = if angle >= -half_pi && angle < 0.0 {
        // 上 (-PI/2) → 右 (0)
        lerp_rgb(COLOR_GEMINI_TOP, COLOR_GEMINI_RIGHT, (angle + half_pi) / half_pi)
    } else if angle >= 0.0 && angle < half_pi {
        // 右 (0) → 下 (+PI/2)
        lerp_rgb(COLOR_GEMINI_RIGHT, COLOR_GEMINI_BOTTOM, angle / half_pi)
    } else if angle >= half_pi {
        // 下 (+PI/2) → 左 (+PI)
        lerp_rgb(COLOR_GEMINI_BOTTOM, COLOR_GEMINI_LEFT, (angle - half_pi) / half_pi)
    } else {
        // 左 (-PI) → 上 (-PI/2)
        lerp_rgb(COLOR_GEMINI_LEFT, COLOR_GEMINI_TOP, (angle + pi) / half_pi)
    };

    // 中心付近をわずかに深みのあるトーンにし、先端へ向けて鮮やかに発色させる
    let r = (dx * dx + dy * dy).sqrt();
    let r_norm = (r / GEMINI_SPARKLE_R).clamp(0.0, 1.0);
    let shade = 0.88 + 0.12 * r_norm;
    [
        (base[0] * shade).clamp(0.0, 255.0),
        (base[1] * shade).clamp(0.0, 255.0),
        (base[2] * shade).clamp(0.0, 255.0),
    ]
}

/// チャレンジ警告時の丸みのある白「!」記号の内外判定。
fn is_inside_warning_bang(px: f32, py: f32) -> bool {
    let dx = px - BADGE_CX;
    let dy = py - BADGE_CY;
    let bar_half_w = BADGE_R * 0.15;
    let bar_top = -BADGE_R * 0.44;
    let bar_bot = BADGE_R * 0.06;
    let seg_sq = dist_sq_point_to_segment(dx, dy, [0.0, bar_top], [0.0, bar_bot]);
    if seg_sq <= bar_half_w * bar_half_w {
        return true;
    }
    let dot_cy = BADGE_R * 0.38;
    let dot_r = BADGE_R * 0.155;
    let ddx = dx;
    let ddy = dy - dot_cy;
    ddx * ddx + ddy * ddy <= dot_r * dot_r
}

/// 共通マスコットアイコンの RGBA バッファに対し、右上円バッジまたは警告表示を 4x4 MSAA で合成する。
pub fn compose_tray_rgba(base_rgba: &[u8], width: u32, height: u32, kind: TrayBadgeKind) -> Vec<u8> {
    if width != ICON_SIZE || height != ICON_SIZE || base_rgba.len() != (width * height * 4) as usize {
        return base_rgba.to_vec();
    }

    let muse_polyline = if kind == TrayBadgeKind::Muse {
        build_muse_m_polyline()
    } else {
        Vec::new()
    };
    let muse_grad_x_min = BADGE_CX - BADGE_R;
    let muse_grad_x_max = BADGE_CX + BADGE_R;

    let mut out = vec![0u8; (width * height * 4) as usize];

    // 4x4 スーパーサンプリング（各サブピクセルで円周・バッジ・シンボルを滑らかにアンチエイリアス合成）
    const SUB: usize = 4;
    const INV_SUB: f32 = 1.0 / SUB as f32;
    const INV_SAMPLES: f32 = 1.0 / (SUB * SUB) as f32;

    for y in 0..height {
        for x in 0..width {
            // 1. ベースマスコット（94% スケール・左下寄り配置）をバイリニア補間で取得
            let px_c = x as f32 + 0.5;
            let py_c = y as f32 + 0.5;
            let src_x = (px_c - BASE_OFFSET_X) / BASE_SCALE - 0.5;
            let src_y = (py_c - BASE_OFFSET_Y) / BASE_SCALE - 0.5;
            let mut pixel = sample_bilinear(base_rgba, width, height, src_x, src_y);

            // 2. 警告時のみ、ベース外周の緑リングを円周ストロークで赤上描き（アンテナ星を汚さず緑縁も残さない）
            if kind == TrayBadgeKind::ChallengeWarning {
                let mut ring_cov = 0.0f32;
                for sy in 0..SUB {
                    let py = y as f32 + (sy as f32 + 0.5) * INV_SUB;
                    for sx in 0..SUB {
                        let px = x as f32 + (sx as f32 + 0.5) * INV_SUB;
                        let r = ((px - SCALED_RING_CX).powi(2) + (py - SCALED_RING_CY).powi(2)).sqrt();
                        if r >= WARN_RING_INNER_R && r <= WARN_RING_OUTER_R {
                            ring_cov += INV_SAMPLES;
                        }
                    }
                }
                if ring_cov > 0.0 {
                    blend_over(&mut pixel, COLOR_ALERT_RED, ring_cov);
                }
            }

            // 3. 右上円バッジの控えめなドロップシャドウ（下方向 +2.2px オフセット）
            let sh_dx = px_c - BADGE_CX;
            let sh_dy = py_c - (BADGE_CY + 2.2);
            let sh_r = (sh_dx * sh_dx + sh_dy * sh_dy).sqrt();
            let sh_inner = BADGE_R - 1.0;
            let sh_outer = BADGE_R + 4.8;
            if sh_r < sh_outer {
                let t = ((sh_outer - sh_r) / (sh_outer - sh_inner)).clamp(0.0, 1.0);
                let shadow_alpha = t * t * 0.24;
                blend_over(&mut pixel, COLOR_SHADOW, shadow_alpha);
            }

            // 4. 右上円バッジ本体＋内包マークを 4x4 MSAA で合成
            let approx_dist = ((px_c - BADGE_CX).powi(2) + (py_c - BADGE_CY).powi(2)).sqrt();
            if approx_dist <= BADGE_R + 1.5 {
                let mut acc_r = 0.0f32;
                let mut acc_g = 0.0f32;
                let mut acc_b = 0.0f32;
                let mut acc_a = 0.0f32;

                let inner_r = BADGE_R - BADGE_RIM_W;

                for sy in 0..SUB {
                    let py = y as f32 + (sy as f32 + 0.5) * INV_SUB;
                    for sx in 0..SUB {
                        let px = x as f32 + (sx as f32 + 0.5) * INV_SUB;
                        let r = ((px - BADGE_CX).powi(2) + (py - BADGE_CY).powi(2)).sqrt();
                        if r > BADGE_R {
                            continue;
                        }
                        let col = match kind {
                            TrayBadgeKind::Muse => {
                                // 青 #0064E0 → 紫 #8C52DC のグラデーション塗り円＋太白輪郭(2%)＋白抜き太字 M
                                if r > inner_r {
                                    COLOR_WHITE
                                } else if is_inside_muse_m(px, py, &muse_polyline) {
                                    COLOR_WHITE
                                } else {
                                    let t = (px - muse_grad_x_min) / (muse_grad_x_max - muse_grad_x_min);
                                    lerp_rgb(COLOR_MUSE_LEFT, COLOR_MUSE_RIGHT, t)
                                }
                            }
                            TrayBadgeKind::Gemini => {
                                // 白円＋白輪郭＋バッジいっぱいに広がる太花弁 4 色スパークル
                                if r > inner_r {
                                    COLOR_WHITE
                                } else if is_inside_gemini_sparkle(px, py) {
                                    eval_gemini_angular_color(px, py)
                                } else {
                                    COLOR_WHITE
                                }
                            }
                            TrayBadgeKind::ChallengeWarning => {
                                if r > inner_r {
                                    COLOR_WHITE
                                } else if is_inside_warning_bang(px, py) {
                                    COLOR_WHITE
                                } else {
                                    COLOR_ALERT_RED
                                }
                            }
                        };
                        acc_r += col[0];
                        acc_g += col[1];
                        acc_b += col[2];
                        acc_a += 1.0;
                    }
                }

                if acc_a > 0.0 {
                    let badge_rgb = [acc_r / acc_a, acc_g / acc_a, acc_b / acc_a];
                    let badge_cov = acc_a * INV_SAMPLES;
                    blend_over(&mut pixel, badge_rgb, badge_cov);
                }
            }

            let idx = ((y * width + x) * 4) as usize;
            out[idx] = pixel[0].round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = pixel[1].round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = pixel[2].round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (pixel[3] * 255.0).round().clamp(0.0, 255.0) as u8;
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

    fn count_matching_in_rect<F>(
        rgba: &[u8],
        width: u32,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
        pred: F,
    ) -> usize
    where
        F: Fn(u8, u8, u8, u8) -> bool,
    {
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * width + x) * 4) as usize;
                if pred(rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]) {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn test_tray_icon_distinguishes_muse_gemini_and_warning_priority() {
        let base = tauri::include_image!("icons/128x128.png");
        assert_eq!(base.width(), ICON_SIZE);
        assert_eq!(base.height(), ICON_SIZE);

        let muse_img = build_tray_icon(ProviderId::Muse, false);
        let gemini_img = build_tray_icon(ProviderId::Gemini, false);
        let warn_muse_img = build_tray_icon(ProviderId::Muse, true);
        let warn_gemini_img = build_tray_icon(ProviderId::Gemini, true);

        // 1. 全アイコンが 128x128 RGBA で正常生成されること
        for img in [&muse_img, &gemini_img, &warn_muse_img, &warn_gemini_img] {
            assert_eq!(img.width(), ICON_SIZE);
            assert_eq!(img.height(), ICON_SIZE);
            assert_eq!(img.rgba().len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        }

        // 2. マスコット左下領域（左目・口・体 x:14..48, y:64..110）は Muse / Gemini で完全一致
        for y in 64..110 {
            for x in 14..48 {
                let idx = ((y * ICON_SIZE + x) * 4) as usize;
                assert_eq!(&muse_img.rgba()[idx..idx + 4], &gemini_img.rgba()[idx..idx + 4]);
            }
        }

        // 3. 右上大型円バッジ領域 (x:48..128, y:0..82) で Muse (青→紫塗り円＋太白輪郭＋白抜きM) と Gemini (白円＋黒輪郭#1E1E22＋4色スパークル) が明確に区別されること
        assert_ne!(muse_img.rgba(), gemini_img.rgba());
        // バッジがキャンバス上端・右端からはみ出さないこと
        assert!(BADGE_CY - BADGE_R >= 0.0 && BADGE_CX + BADGE_R <= ICON_SIZE_F);
        // Muse: 青〜紫グラデーション塗りつぶし円＋白抜き太字 M・太白輪郭ピクセルが存在すること
        assert!(
            count_matching_in_rect(muse_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
                a > 240 && b > 190 && g < 140 && r < 165
            }) > 1900
        );
        assert!(
            count_matching_in_rect(muse_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
                a > 240 && r > 245 && g > 245 && b > 245
            }) > 1100
        );
        // Gemini: 白円背景＋白輪郭（黒枠なし）＋バッジいっぱいに拡大された太花弁4色（赤・青・緑・黄）が存在すること
        assert!(
            count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
                a > 240 && r > 245 && g > 245 && b > 245
            }) > 1500
        );
        let gem_dark_rim = count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
            a > 240 && r < 60 && g < 60 && b < 65
        });
        assert_eq!(gem_dark_rim, 0, "Gemini badge must use white border (no dark rim): {}", gem_dark_rim);
        let gem_red = count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
            a > 240 && r > 180 && g < 110 && b < 90
        });
        let gem_blue = count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
            a > 240 && b > 180 && r < 110 && g > 90
        });
        let gem_green = count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
            a > 240 && g > 130 && r < 95 && b < 110
        });
        let gem_yellow = count_matching_in_rect(gemini_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
            a > 240 && r > 200 && g > 140 && b < 60
        });
        assert!(gem_red > 250, "Gemini top red petal too small: {}", gem_red);
        assert!(gem_blue > 250, "Gemini right blue petal too small: {}", gem_blue);
        assert!(gem_green > 250, "Gemini bottom green petal too small: {}", gem_green);
        assert!(gem_yellow > 250, "Gemini left yellow petal too small: {}", gem_yellow);

        // 4. チャレンジ警告時は同じ大型右上バッジを赤警告(!)＋外周赤リング上描きで上書きし競合させないこと
        assert_eq!(warn_muse_img.rgba(), warn_gemini_img.rgba());
        assert!(
            count_matching_in_rect(warn_muse_img.rgba(), 128, 48, 0, 128, 82, |r, g, b, a| {
                a > 240 && r > 200 && g < 60 && b < 60
            }) > 2200
        );
        // 警告時の外周左縁に赤リングが上描きされていること
        assert!(
            count_matching_in_rect(warn_muse_img.rgba(), 128, 0, 30, 14, 105, |r, g, b, a| {
                a > 200 && r > 180 && g < 70 && b < 70
            }) > 80
        );
        // 警告時でもマスコット内側の顔領域（x:22..44, y:62..92）には赤が侵入しないこと
        let face_red = count_matching_in_rect(warn_muse_img.rgba(), 128, 22, 62, 44, 92, |r, g, b, a| {
            a > 120 && r > 180 && g < 70 && b < 70
        });
        assert_eq!(face_red, 0, "Warning red ring must not tint the mascot face");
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

        // fail-closed: blocked=true かつ origin 不明時は警告側へ倒す
        let unknown_origin = ChallengeState {
            blocked: true,
            origin: "".to_string(),
            kind: "captcha".to_string(),
            ..ChallengeState::default()
        };
        assert!(is_automation_challenge_warning(&unknown_origin));

        assert_eq!(format_tray_tooltip(&MUSE_PROVIDER, false), "Desktop Mascot for PersonalAI (Muse)");
        assert_eq!(format_tray_tooltip(&GEMINI_PROVIDER, false), "Desktop Mascot for PersonalAI (Gemini)");
        assert!(format_tray_tooltip(&MUSE_PROVIDER, true).contains("Desktop Mascot for PersonalAI (Muse)"));
        assert!(format_tray_tooltip(&MUSE_PROVIDER, true).contains("要確認"));
        assert!(format_tray_tooltip(&GEMINI_PROVIDER, true).contains("Desktop Mascot for PersonalAI (Gemini)"));

        assert_eq!(format_tray_menu_header(&MUSE_PROVIDER, false), "Desktop Mascot for PersonalAI (Muse)");
        assert_eq!(format_tray_menu_header(&GEMINI_PROVIDER, false), "Desktop Mascot for PersonalAI (Gemini)");
        assert!(format_tray_menu_header(&GEMINI_PROVIDER, true).contains("要確認"));
        assert!(format_tray_menu_header(&GEMINI_PROVIDER, true).contains("Desktop Mascot for PersonalAI (Gemini)"));
    }
}
