use std::sync::OnceLock;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder,
    Pixmap, Point, PremultipliedColorU8, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

static CACHED_FONT: OnceLock<Option<FontVec>> = OnceLock::new();

fn load_system_font() -> Option<&'static FontVec> {
    CACHED_FONT
        .get_or_init(|| {
            let candidates = [
                r"C:\Windows\Fonts\arial.ttf",
                r"C:\Windows\Fonts\segoeui.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/System/Library/Fonts/Helvetica.ttc",
            ];
            for path in candidates {
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok(font) = FontVec::try_from_vec(bytes) {
                        return Some(font);
                    }
                }
            }
            None
        })
        .as_ref()
}

pub fn strip_non_bmp(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            let code = c as u32;
            code <= 0xFFFF && !(0x2190..=0x2BFF).contains(&code) && code != 0xFE0F && code != 0x20E3
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn shorten_text(text: &str, max_chars: usize) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= max_chars {
        clean
    } else {
        let mut s: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        s = s.trim_end().to_string();
        s.push('…');
        s
    }
}

fn format_price_num(val: f64) -> String {
    let n = val.round() as i64;
    let s = n.abs().to_string();
    let mut rev = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            rev.push('.');
        }
        rev.push(ch);
    }
    if n < 0 {
        rev.push('-');
    }
    rev.chars().rev().collect()
}

fn parse_hex(hex: &str, alpha: u8) -> Color {
    let s = hex.trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color::from_rgba8(r, g, b, alpha);
        }
    }
    Color::from_rgba8(255, 255, 255, alpha)
}

fn solid_paint(color: Color) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(color),
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
    }
}

#[derive(Clone, Copy)]
enum TextAlign {
    Left,
    Center,
    Right,
}

fn blend_pixel(pixmap: &mut Pixmap, px: i32, py: i32, rgba: (u8, u8, u8, u8), coverage: f32) {
    let w = pixmap.width() as i32;
    let h = pixmap.height() as i32;
    if px < 0 || py < 0 || px >= w || py >= h || coverage <= 0.001 {
        return;
    }
    let sa = (coverage * (rgba.3 as f32 / 255.0)).clamp(0.0, 1.0);
    if sa <= 0.001 {
        return;
    }
    let idx = (py as usize) * (w as usize) + (px as usize);
    let dst = pixmap.pixels()[idx];
    let inv = 1.0 - sa;
    let out_a = ((sa * 255.0 + (dst.alpha() as f32) * inv)
        .round()
        .clamp(0.0, 255.0)) as u8;
    let out_r = (((rgba.0 as f32) * sa + (dst.red() as f32) * inv)
        .round()
        .clamp(0.0, out_a as f32)) as u8;
    let out_g = (((rgba.1 as f32) * sa + (dst.green() as f32) * inv)
        .round()
        .clamp(0.0, out_a as f32)) as u8;
    let out_b = (((rgba.2 as f32) * sa + (dst.blue() as f32) * inv)
        .round()
        .clamp(0.0, out_a as f32)) as u8;
    if let Some(c) = PremultipliedColorU8::from_rgba(out_r, out_g, out_b, out_a) {
        pixmap.pixels_mut()[idx] = c;
    }
}

fn fallback_glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        _ => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    }
}

fn draw_text(
    pixmap: &mut Pixmap,
    text: &str,
    x: f32,
    y: f32,
    size_px: f32,
    rgba: (u8, u8, u8, u8),
    align: TextAlign,
) {
    let clean = strip_non_bmp(text);
    if clean.is_empty() {
        return;
    }
    if let Some(font) = load_system_font() {
        let scale = PxScale::from(size_px);
        let scaled = font.as_scaled(scale);
        let mut total_w = 0.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in clean.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                total_w += scaled.kern(p, gid);
            }
            total_w += scaled.h_advance(gid);
            prev = Some(gid);
        }
        let start_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - total_w * 0.5,
            TextAlign::Right => x - total_w,
        };
        let baseline_y = y + scaled.ascent();
        let mut caret_x = start_x;
        let mut prev_gid: Option<ab_glyph::GlyphId> = None;
        for ch in clean.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev_gid {
                caret_x += scaled.kern(p, gid);
            }
            let glyph = gid.with_scale_and_position(scale, point(caret_x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    blend_pixel(
                        pixmap,
                        bounds.min.x as i32 + gx as i32,
                        bounds.min.y as i32 + gy as i32,
                        rgba,
                        cov,
                    );
                });
            }
            caret_x += scaled.h_advance(gid);
            prev_gid = Some(gid);
        }
        return;
    }

    let cell = (size_px / 8.0).max(1.0).round() as i32;
    let chars: Vec<char> = clean.chars().collect();
    let total_w = (chars.len() as i32) * 6 * cell;
    let mut cx = match align {
        TextAlign::Left => x.round() as i32,
        TextAlign::Center => (x - total_w as f32 * 0.5).round() as i32,
        TextAlign::Right => (x - total_w as f32).round() as i32,
    };
    let cy = y.round() as i32;
    for ch in chars {
        let bitmap = fallback_glyph(ch);
        for (row_idx, row_bits) in bitmap.iter().enumerate() {
            for col_idx in 0..5 {
                if (row_bits >> (4 - col_idx)) & 1 == 1 {
                    for dy in 0..cell {
                        for dx in 0..cell {
                            blend_pixel(
                                pixmap,
                                cx + col_idx * cell + dx,
                                cy + (row_idx as i32) * cell + dy,
                                rgba,
                                1.0,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * cell;
    }
}

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(&path, &solid_paint(color), FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color, width: f32) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        let path = PathBuilder::from_rect(rect);
        let mut st = Stroke::default();
        st.width = width;
        pixmap.stroke_path(&path, &solid_paint(color), &st, Transform::identity(), None);
    }
}

fn draw_line(pixmap: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(p) = pb.finish() {
        let mut st = Stroke::default();
        st.width = width;
        st.line_cap = LineCap::Round;
        pixmap.stroke_path(&p, &solid_paint(color), &st, Transform::identity(), None);
    }
}

fn draw_dashed_line(
    pixmap: &mut Pixmap,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    color: Color,
    width: f32,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(p) = pb.finish() {
        let mut st = Stroke::default();
        st.width = width;
        st.dash = StrokeDash::new(vec![6.0, 5.0], 0.0);
        pixmap.stroke_path(&p, &solid_paint(color), &st, Transform::identity(), None);
    }
}

fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color) {
    if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
        pixmap.fill_path(&circle, &solid_paint(color), FillRule::Winding, Transform::identity(), None);
    }
}

pub fn render_crypto_coin_chart(
    coin_name: &str,
    ticker: &str,
    raw_prices: &[f64],
) -> anyhow::Result<Vec<u8>> {
    let w = 1000_u32;
    let h = 520_u32;
    let mut pixmap = Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("Pixmap alloc error"))?;
    pixmap.fill(parse_hex("#0B0E11", 255));

    let prices: Vec<f64> = if raw_prices.is_empty() {
        vec![100.0]
    } else {
        raw_prices.to_vec()
    };
    let is_up = prices.last().copied().unwrap_or(0.0) >= prices.first().copied().unwrap_or(0.0);
    let line_hex = if is_up { "#0ECB81" } else { "#F6465D" };

    let left = 92.0_f32;
    let right = 885.0_f32;
    let top = 74.0_f32;
    let bottom = 468.0_f32;
    let plot_w = right - left;
    let plot_h = bottom - top;

    // Grid
    for i in 0..=4 {
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_dashed_line(&mut pixmap, left, gy, right, gy, parse_hex("#1E2329", 210), 1.0);
    }
    draw_line(&mut pixmap, left, top, left, bottom, parse_hex("#1E2329", 255), 1.5);
    draw_line(&mut pixmap, left, bottom, right, bottom, parse_hex("#1E2329", 255), 1.5);

    let min_p = prices.iter().copied().fold(f64::INFINITY, f64::min);
    let max_p = prices.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max_p - min_p).max((max_p.abs() * 0.12).max(4.0));
    let y_min = (min_p - span * 0.15).max(0.0);
    let y_max = max_p + span * 0.15;
    let y_range = (y_max - y_min).max(1.0);

    let n = prices.len();
    let map_x = |idx: usize| -> f32 {
        if n <= 1 {
            left + plot_w * 0.5
        } else {
            left + (idx as f32 / (n - 1) as f32) * plot_w
        }
    };
    let map_y = |v: f64| -> f32 {
        let norm = ((v - y_min) / y_range).clamp(0.0, 1.0) as f32;
        bottom - norm * plot_h
    };

    // Volume bars at bottom
    let volumes: Vec<f64> = prices
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == 0 {
                5000.0
            } else {
                (p - prices[i - 1]).abs() * 1500.0 + 1200.0
            }
        })
        .collect();
    let max_vol = volumes.iter().copied().fold(1.0_f64, f64::max);
    let bar_w = if n > 1 {
        (plot_w / (n as f32) * 0.55).clamp(4.0, 26.0)
    } else {
        20.0
    };
    for (i, &vol) in volumes.iter().enumerate() {
        let up = i == 0 || prices[i] >= prices[i - 1];
        let v_hex = if up { "#0ECB81" } else { "#F6465D" };
        let bh = ((vol / max_vol) as f32 * (plot_h * 0.24)).max(3.0);
        let cx = map_x(i);
        fill_rect(
            &mut pixmap,
            cx - bar_w * 0.5,
            bottom - bh,
            bar_w,
            bh,
            parse_hex(v_hex, 42),
        );
    }

    // SMA-5 dashed line
    if n >= 2 {
        let mut sma_pb = PathBuilder::new();
        for i in 0..n {
            let start = i.saturating_sub(4);
            let slice = &prices[start..=i];
            let avg = slice.iter().sum::<f64>() / (slice.len() as f64);
            let px = map_x(i);
            let py = map_y(avg);
            if i == 0 {
                sma_pb.move_to(px, py);
            } else {
                sma_pb.line_to(px, py);
            }
        }
        if let Some(p) = sma_pb.finish() {
            let mut st = Stroke::default();
            st.width = 1.6;
            st.dash = StrokeDash::new(vec![6.0, 4.0], 0.0);
            pixmap.stroke_path(&p, &solid_paint(parse_hex("#5E6673", 180)), &st, Transform::identity(), None);
        }
    }

    // Area + Glow + Line
    let pts: Vec<(f32, f32)> = if n == 1 {
        vec![(left + 20.0, map_y(prices[0])), (right - 20.0, map_y(prices[0]))]
    } else {
        (0..n).map(|i| (map_x(i), map_y(prices[i]))).collect()
    };

    let mut area_pb = PathBuilder::new();
    area_pb.move_to(pts[0].0, bottom);
    for &(px, py) in &pts {
        area_pb.line_to(px, py);
    }
    area_pb.line_to(pts.last().unwrap().0, bottom);
    area_pb.close();
    if let Some(ap) = area_pb.finish() {
        pixmap.fill_path(&ap, &solid_paint(parse_hex(line_hex, 34)), FillRule::Winding, Transform::identity(), None);
    }

    let mut line_pb = PathBuilder::new();
    line_pb.move_to(pts[0].0, pts[0].1);
    for &(px, py) in &pts[1..] {
        line_pb.line_to(px, py);
    }
    if let Some(lp) = line_pb.finish() {
        for &(gw, ga) in &[(12.0, 18_u8), (7.0, 40_u8), (3.0, 255_u8)] {
            let mut st = Stroke::default();
            st.width = gw;
            st.line_cap = LineCap::Round;
            st.line_join = LineJoin::Round;
            pixmap.stroke_path(&lp, &solid_paint(parse_hex(line_hex, ga)), &st, Transform::identity(), None);
        }
    }

    // Endpoint dot & price badge
    let &(lx, ly) = pts.last().unwrap();
    fill_circle(&mut pixmap, lx, ly, 5.5, parse_hex(line_hex, 255));
    fill_circle(&mut pixmap, lx, ly, 2.5, Color::WHITE);

    let last_val = prices.last().copied().unwrap_or(0.0);
    let badge_text = format_price_num(last_val);
    let badge_y = (ly - 13.0).clamp(top, bottom - 26.0);
    fill_rect(&mut pixmap, right + 8.0, badge_y, 94.0, 26.0, parse_hex(line_hex, 220));
    draw_text(&mut pixmap, &badge_text, right + 55.0, badge_y + 5.0, 14.0, (255, 255, 255, 255), TextAlign::Center);

    // Header & Y ticks
    draw_text(
        &mut pixmap,
        &format!("{} ({})", strip_non_bmp(coin_name), strip_non_bmp(ticker)),
        left,
        24.0,
        22.0,
        (234, 236, 239, 255),
        TextAlign::Left,
    );
    for i in 0..=4 {
        let v = y_min + y_range * (i as f64 / 4.0);
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_text(&mut pixmap, &format_price_num(v), left - 10.0, gy - 7.0, 13.0, (132, 142, 156, 255), TextAlign::Right);
    }

    pixmap.encode_png().map_err(|e| anyhow::anyhow!("PNG error: {e}"))
}

pub fn render_crypto_global_chart(series: &[(String, Vec<f64>)]) -> anyhow::Result<Vec<u8>> {
    let w = 1000_u32;
    let h = 560_u32;
    let mut pixmap = Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("Pixmap alloc error"))?;
    pixmap.fill(parse_hex("#0B0E14", 255));

    let colors = ["#00FFA3", "#FF3B30", "#00B8FF", "#FFD600", "#FF00FF", "#38BDF8"];
    let left = 92.0_f32;
    let right = 955.0_f32;
    let top = 80.0_f32;
    let bottom = 505.0_f32;
    let plot_w = right - left;
    let plot_h = bottom - top;

    draw_text(&mut pixmap, "GLOBAL MARKET INDEX", 500.0, 26.0, 24.0, (255, 255, 255, 255), TextAlign::Center);

    for i in 0..=4 {
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_dashed_line(&mut pixmap, left, gy, right, gy, parse_hex("#1A1D24", 220), 1.0);
    }

    // Normalize each coin series cleanly across its actual prices
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for (_, ps) in series.iter().take(6) {
        for &p in ps {
            y_min = y_min.min(p);
            y_max = y_max.max(p);
        }
    }
    if !y_min.is_finite() || !y_max.is_finite() {
        y_min = 0.0;
        y_max = 100.0;
    }
    if (y_max - y_min).abs() < 1.0 {
        y_max = y_min + 10.0;
    }

    for (idx, (ticker, ps)) in series.iter().take(6).enumerate() {
        if ps.is_empty() {
            continue;
        }
        let col = colors[idx % colors.len()];
        let n = ps.len();
        let mut pb = PathBuilder::new();
        for (i, &p) in ps.iter().enumerate() {
            let px = if n <= 1 {
                left + plot_w * 0.5
            } else {
                left + (i as f32 / (n - 1) as f32) * plot_w
            };
            let py = bottom - (((p - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32) * plot_h;
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        if let Some(path) = pb.finish() {
            let mut glow = Stroke::default();
            glow.width = 6.0;
            pixmap.stroke_path(&path, &solid_paint(parse_hex(col, 30)), &glow, Transform::identity(), None);
            let mut st = Stroke::default();
            st.width = 2.6;
            st.line_cap = LineCap::Round;
            pixmap.stroke_path(&path, &solid_paint(parse_hex(col, 240)), &st, Transform::identity(), None);
        }

        // Legend box top-left
        let ly = top + 12.0 + (idx as f32) * 24.0;
        fill_rect(&mut pixmap, left + 12.0, ly, 16.0, 10.0, parse_hex(col, 255));
        draw_text(&mut pixmap, ticker, left + 36.0, ly - 3.0, 14.0, (255, 255, 255, 255), TextAlign::Left);
    }

    for i in 0..=4 {
        let v = y_min + (y_max - y_min) * (i as f64 / 4.0);
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_text(&mut pixmap, &format_price_num(v), left - 10.0, gy - 7.0, 13.0, (107, 114, 128, 255), TextAlign::Right);
    }

    pixmap.encode_png().map_err(|e| anyhow::anyhow!("PNG error: {e}"))
}

pub fn render_stock_chart(name: &str, _ticker: &str, raw_prices: &[f64]) -> anyhow::Result<Vec<u8>> {
    let w = 1000_u32;
    let h = 520_u32;
    let mut pixmap = Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("Pixmap alloc error"))?;
    pixmap.fill(parse_hex("#050A12", 255));

    let prices = if raw_prices.is_empty() {
        vec![1000.0]
    } else {
        raw_prices.to_vec()
    };
    let is_up = prices.last().copied().unwrap_or(0.0) >= prices.first().copied().unwrap_or(0.0);
    let main_hex = if is_up { "#FBC02D" } else { "#90A4AE" };

    let left = 92.0_f32;
    let right = 885.0_f32;
    let top = 76.0_f32;
    let bottom = 470.0_f32;
    let plot_w = right - left;
    let plot_h = bottom - top;

    draw_text(
        &mut pixmap,
        &format!("CORPORATE INDEX: {}", strip_non_bmp(name).to_uppercase()),
        500.0,
        24.0,
        21.0,
        (255, 255, 255, 255),
        TextAlign::Center,
    );

    for i in 0..=4 {
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_dashed_line(&mut pixmap, left, gy, right, gy, parse_hex("#1C2735", 170), 1.0);
    }

    let min_p = prices.iter().copied().fold(f64::INFINITY, f64::min);
    let max_p = prices.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max_p - min_p).max((max_p * 0.10).max(50.0));
    let y_min = (min_p - span * 0.12).max(0.0);
    let y_max = max_p + span * 0.12;
    let y_range = (y_max - y_min).max(1.0);

    let n = prices.len();
    let pts: Vec<(f32, f32)> = if n == 1 {
        let py = bottom - (((prices[0] - y_min) / y_range).clamp(0.0, 1.0) as f32) * plot_h;
        vec![(left + 24.0, py), (right - 24.0, py)]
    } else {
        prices
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let px = left + (i as f32 / (n - 1) as f32) * plot_w;
                let py = bottom - (((v - y_min) / y_range).clamp(0.0, 1.0) as f32) * plot_h;
                (px, py)
            })
            .collect()
    };

    let mut area_pb = PathBuilder::new();
    area_pb.move_to(pts[0].0, bottom);
    for &(px, py) in &pts {
        area_pb.line_to(px, py);
    }
    area_pb.line_to(pts.last().unwrap().0, bottom);
    area_pb.close();
    if let Some(ap) = area_pb.finish() {
        pixmap.fill_path(&ap, &solid_paint(parse_hex(main_hex, 24)), FillRule::Winding, Transform::identity(), None);
    }

    let mut lp = PathBuilder::new();
    lp.move_to(pts[0].0, pts[0].1);
    for &(px, py) in &pts[1..] {
        lp.line_to(px, py);
    }
    if let Some(p) = lp.finish() {
        let mut glow = Stroke::default();
        glow.width = 6.0;
        pixmap.stroke_path(&p, &solid_paint(parse_hex(main_hex, 30)), &glow, Transform::identity(), None);
        let mut st = Stroke::default();
        st.width = 3.0;
        st.line_cap = LineCap::Round;
        pixmap.stroke_path(&p, &solid_paint(parse_hex(main_hex, 255)), &st, Transform::identity(), None);
    }

    for &(px, py) in &pts {
        fill_circle(&mut pixmap, px, py, 3.8, parse_hex(main_hex, 150));
    }
    let &(lx, ly) = pts.last().unwrap();
    fill_circle(&mut pixmap, lx, ly, 7.0, parse_hex(main_hex, 255));
    fill_circle(&mut pixmap, lx, ly, 4.0, Color::WHITE);

    let last_val = prices.last().copied().unwrap_or(0.0);
    let badge_y = (ly - 13.0).clamp(top, bottom - 26.0);
    fill_rect(&mut pixmap, right + 8.0, badge_y, 94.0, 26.0, parse_hex(main_hex, 255));
    draw_text(&mut pixmap, &format_price_num(last_val), right + 55.0, badge_y + 5.0, 14.0, (0, 0, 0, 255), TextAlign::Center);

    for i in 0..=4 {
        let v = y_min + y_range * (i as f64 / 4.0);
        let gy = bottom - plot_h * (i as f32 / 4.0);
        draw_text(&mut pixmap, &format_price_num(v), left - 10.0, gy - 7.0, 13.0, (84, 110, 122, 255), TextAlign::Right);
    }

    pixmap.encode_png().map_err(|e| anyhow::anyhow!("PNG error: {e}"))
}

pub fn render_bunker_dossier_png(
    player_name: &str,
    seat: usize,
    sc_title: &str,
    sc_bunker: &str,
    cards: &[(String, String, bool)],
    special: Option<(&str, &str, bool)>,
) -> anyhow::Result<Vec<u8>> {
    let width = 760_u32;
    let row_h = 46_u32;
    let top = 170_u32;
    let rows = cards.len().max(1) as u32;
    let height = top + rows * row_h + 190;

    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| anyhow::anyhow!("Pixmap alloc error"))?;
    pixmap.fill(Color::from_rgba8(18, 20, 26, 255));

    let wf = width as f32;
    let hf = height as f32;

    stroke_rect(&mut pixmap, 18.0, 18.0, wf - 36.0, hf - 36.0, Color::from_rgba8(60, 70, 90, 255), 3.0);
    stroke_rect(&mut pixmap, 24.0, 24.0, wf - 48.0, hf - 48.0, Color::from_rgba8(40, 48, 62, 255), 1.0);
    stroke_rect(&mut pixmap, wf - 232.0, 34.0, 192.0, 38.0, Color::from_rgba8(200, 40, 40, 255), 2.0);
    draw_text(&mut pixmap, "ГРИФ: СЕКРЕТНО", wf - 136.0, 44.0, 17.0, (220, 50, 50, 255), TextAlign::Center);

    draw_text(&mut pixmap, "ЛИЧНОЕ ДЕЛО ВЫЖИВАЮЩЕГО", 40.0, 38.0, 24.0, (240, 200, 80, 255), TextAlign::Left);
    draw_text(
        &mut pixmap,
        &format!("Объект: {}  |  Место #{}", strip_non_bmp(player_name), seat),
        40.0,
        78.0,
        18.0,
        (200, 210, 225, 255),
        TextAlign::Left,
    );
    draw_text(
        &mut pixmap,
        &format!("Катастрофа: {}  |  Бункер: {}", strip_non_bmp(sc_title), strip_non_bmp(sc_bunker)),
        40.0,
        106.0,
        13.0,
        (150, 160, 180, 255),
        TextAlign::Left,
    );
    draw_line(&mut pixmap, 40.0, 132.0, wf - 40.0, 132.0, Color::from_rgba8(70, 80, 100, 255), 2.0);
    draw_text(&mut pixmap, "ХАРАКТЕРИСТИКИ ПЕРСОНАЖА", 40.0, 142.0, 18.0, (180, 200, 240, 255), TextAlign::Left);

    let mut y = top as f32;
    for (cat_name, value, rev) in cards {
        let fill_col = if *rev {
            Color::from_rgba8(30, 45, 60, 255)
        } else {
            Color::from_rgba8(25, 28, 36, 255)
        };
        let border_col = if *rev {
            Color::from_rgba8(70, 150, 220, 255)
        } else {
            Color::from_rgba8(45, 50, 65, 255)
        };
        fill_rect(&mut pixmap, 40.0, y, wf - 80.0, (row_h - 6) as f32, fill_col);
        stroke_rect(&mut pixmap, 40.0, y, wf - 80.0, (row_h - 6) as f32, border_col, 1.0);

        let status = if *rev { "[OPEN]" } else { "[LOCK]" };
        draw_text(
            &mut pixmap,
            &format!("{status} {}:", strip_non_bmp(cat_name)),
            50.0,
            y + 12.0,
            15.0,
            (220, 225, 235, 255),
            TextAlign::Left,
        );
        let val_col = if *rev { (100, 230, 140, 255) } else { (240, 210, 130, 255) };
        draw_text(
            &mut pixmap,
            &shorten_text(&strip_non_bmp(value), 44),
            300.0,
            y + 12.0,
            15.0,
            val_col,
            TextAlign::Left,
        );
        y += row_h as f32;
    }

    y += 12.0;
    draw_line(&mut pixmap, 40.0, y, wf - 40.0, y, Color::from_rgba8(70, 80, 100, 255), 1.0);
    y += 16.0;
    draw_text(&mut pixmap, "СПЕЦИАЛЬНАЯ КАРТА", 40.0, y, 18.0, (240, 180, 80, 255), TextAlign::Left);
    y += 32.0;

    if let Some((sc_name, sc_desc, used)) = special {
        let used_tag = if used { " (ИСПОЛЬЗОВАНА)" } else { "" };
        fill_rect(&mut pixmap, 40.0, y, wf - 80.0, 60.0, Color::from_rgba8(35, 30, 20, 255));
        stroke_rect(&mut pixmap, 40.0, y, wf - 80.0, 60.0, Color::from_rgba8(180, 130, 40, 255), 1.0);
        draw_text(
            &mut pixmap,
            &format!("{}{used_tag}", strip_non_bmp(sc_name)),
            50.0,
            y + 8.0,
            15.0,
            (255, 220, 120, 255),
            TextAlign::Left,
        );
        draw_text(
            &mut pixmap,
            &shorten_text(&strip_non_bmp(sc_desc), 78),
            50.0,
            y + 32.0,
            13.0,
            (190, 180, 160, 255),
            TextAlign::Left,
        );
    } else {
        draw_text(&mut pixmap, "Отсутствует", 40.0, y, 15.0, (120, 120, 120, 255), TextAlign::Left);
    }

    draw_text(
        &mut pixmap,
        "Система автоматического контроля бункеров v4.0",
        40.0,
        hf - 44.0,
        13.0,
        (80, 90, 110, 255),
        TextAlign::Left,
    );

    pixmap.encode_png().map_err(|e| anyhow::anyhow!("PNG error: {e}"))
}

pub fn render_fallback_card_png(
    card_num: &str,
    name: &str,
    rarity_label: &str,
    accent: (u8, u8, u8),
    bg: (u8, u8, u8),
) -> anyhow::Result<Vec<u8>> {
    let w = 640_u32;
    let h = 420_u32;
    let mut pixmap = Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("Pixmap alloc error"))?;
    pixmap.fill(Color::from_rgba8(bg.0, bg.1, bg.2, 255));

    let grad = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w as f32, h as f32),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(bg.0, bg.1, bg.2, 255)),
            GradientStop::new(1.0, Color::from_rgba8(accent.0 / 4, accent.1 / 4, accent.2 / 4, 255)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    if let Some(sh) = grad {
        if let Some(r) = Rect::from_xywh(0.0, 0.0, w as f32, h as f32) {
            let p = PathBuilder::from_rect(r);
            let paint = Paint {
                shader: sh,
                blend_mode: BlendMode::SourceOver,
                anti_alias: false,
                force_hq_pipeline: false,
            };
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    let ac = Color::from_rgba8(accent.0, accent.1, accent.2, 255);
    stroke_rect(&mut pixmap, 18.0, 18.0, 604.0, 384.0, ac, 4.0);
    stroke_rect(&mut pixmap, 28.0, 28.0, 584.0, 364.0, Color::from_rgba8(accent.0, accent.1, accent.2, 120), 1.5);

    fill_circle(&mut pixmap, 320.0, 180.0, 82.0, Color::from_rgba8(accent.0, accent.1, accent.2, 42));
    draw_text(&mut pixmap, &format!("#{card_num}"), 320.0, 160.0, 44.0, (accent.0, accent.1, accent.2, 255), TextAlign::Center);
    draw_text(&mut pixmap, &shorten_text(&strip_non_bmp(name), 36), 320.0, 290.0, 22.0, (255, 255, 255, 255), TextAlign::Center);
    draw_text(&mut pixmap, &strip_non_bmp(rarity_label), 320.0, 336.0, 17.0, (accent.0, accent.1, accent.2, 255), TextAlign::Center);

    pixmap.encode_png().map_err(|e| anyhow::anyhow!("PNG error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_stage5_png_charts_validly() {
        let c1 = render_crypto_coin_chart("СырКоин", "CSYR", &[100.0, 108.0, 102.0, 125.0]).unwrap();
        assert_eq!(&c1[..8], b"\x89PNG\r\n\x1a\n");

        let g1 = render_crypto_global_chart(&[
            ("CSYR".into(), vec![100.0, 110.0, 120.0]),
            ("ESYR".into(), vec![250.0, 240.0, 260.0]),
        ])
        .unwrap();
        assert_eq!(&g1[..8], b"\x89PNG\r\n\x1a\n");

        let s1 = render_stock_chart("ГазСыр", "CHZP", &[1000.0, 1120.0, 990.0, 1300.0]).unwrap();
        assert_eq!(&s1[..8], b"\x89PNG\r\n\x1a\n");

        let d1 = render_bunker_dossier_png(
            "Тест Игрок",
            1,
            "Ядерная война",
            "Бункер Омега-7",
            &[
                ("Профессия".into(), "Хирург — 12 лет".into(), true),
                ("Здоровье".into(), "Полностью здоров".into(), false),
            ],
            Some(("Иммунитет", "В этом раунде вас нельзя изгнать.", false)),
        )
        .unwrap();
        assert_eq!(&d1[..8], b"\x89PNG\r\n\x1a\n");

        let card1 = render_fallback_card_png("77", "Хрюшка-Аномалия", "Секретная", (255, 120, 210), (36, 16, 44)).unwrap();
        assert_eq!(&card1[..8], b"\x89PNG\r\n\x1a\n");
    }
}
