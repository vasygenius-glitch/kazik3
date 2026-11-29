use std::sync::OnceLock;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use serde::{Deserialize, Serialize};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder,
    Pixmap, Point, PremultipliedColorU8, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrashTheme {
    Neon,
    Sunset,
    Matrix,
    Ocean,
    Inferno,
    Galaxy,
    Aurora,
    Cyberpunk,
}

impl CrashTheme {
    pub const ALL: [CrashTheme; 8] = [
        CrashTheme::Neon,
        CrashTheme::Sunset,
        CrashTheme::Matrix,
        CrashTheme::Ocean,
        CrashTheme::Inferno,
        CrashTheme::Galaxy,
        CrashTheme::Aurora,
        CrashTheme::Cyberpunk,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            CrashTheme::Neon => "neon",
            CrashTheme::Sunset => "sunset",
            CrashTheme::Matrix => "matrix",
            CrashTheme::Ocean => "ocean",
            CrashTheme::Inferno => "inferno",
            CrashTheme::Galaxy => "galaxy",
            CrashTheme::Aurora => "aurora",
            CrashTheme::Cyberpunk => "cyberpunk",
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            CrashTheme::Neon => "Neon",
            CrashTheme::Sunset => "Sunset",
            CrashTheme::Matrix => "Matrix",
            CrashTheme::Ocean => "Ocean",
            CrashTheme::Inferno => "Inferno",
            CrashTheme::Galaxy => "Galaxy",
            CrashTheme::Aurora => "Aurora",
            CrashTheme::Cyberpunk => "Cyberpunk",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "neon" => Some(CrashTheme::Neon),
            "sunset" => Some(CrashTheme::Sunset),
            "matrix" => Some(CrashTheme::Matrix),
            "ocean" => Some(CrashTheme::Ocean),
            "inferno" => Some(CrashTheme::Inferno),
            "galaxy" => Some(CrashTheme::Galaxy),
            "aurora" => Some(CrashTheme::Aurora),
            "cyberpunk" => Some(CrashTheme::Cyberpunk),
            _ => None,
        }
    }

    pub fn palette(&self) -> ThemePalette {
        match self {
            CrashTheme::Neon => ThemePalette {
                bg_top: "#0b0420",
                bg_bot: "#1a0b3d",
                grid: "#3d2a6b",
                line: "#00fff7",
                line_glow: "#9d4dff",
                fill_top: "#ff00d4",
                text: "#f0f0ff",
                accent: "#ff2bd6",
                crash: "#ff3355",
                win: "#33ff99",
                rocket: "#ffdd33",
            },
            CrashTheme::Sunset => ThemePalette {
                bg_top: "#1d0030",
                bg_bot: "#ff5e3a",
                grid: "#5a2a4d",
                line: "#ffd166",
                line_glow: "#ff6b6b",
                fill_top: "#ff006e",
                text: "#fff7e6",
                accent: "#ff9e00",
                crash: "#d00000",
                win: "#90ee90",
                rocket: "#ffd700",
            },
            CrashTheme::Matrix => ThemePalette {
                bg_top: "#000000",
                bg_bot: "#001a00",
                grid: "#003300",
                line: "#00ff41",
                line_glow: "#39ff14",
                fill_top: "#00ff41",
                text: "#b6ffb6",
                accent: "#00ff88",
                crash: "#ff0040",
                win: "#00ff41",
                rocket: "#80ff80",
            },
            CrashTheme::Ocean => ThemePalette {
                bg_top: "#001f3f",
                bg_bot: "#0074d9",
                grid: "#0a3d62",
                line: "#7fdbff",
                line_glow: "#39c0ed",
                fill_top: "#01baef",
                text: "#e8f6ff",
                accent: "#48cae4",
                crash: "#ff4d6d",
                win: "#caffbf",
                rocket: "#ffdd00",
            },
            CrashTheme::Inferno => ThemePalette {
                bg_top: "#1a0000",
                bg_bot: "#5a0000",
                grid: "#3d0a0a",
                line: "#ff6b35",
                line_glow: "#ff4d00",
                fill_top: "#ffba08",
                text: "#ffe0b3",
                accent: "#ff9500",
                crash: "#ff0a54",
                win: "#ffe066",
                rocket: "#ffe066",
            },
            CrashTheme::Galaxy => ThemePalette {
                bg_top: "#0a0a23",
                bg_bot: "#231942",
                grid: "#5e548e",
                line: "#e0aaff",
                line_glow: "#c77dff",
                fill_top: "#9d4edd",
                text: "#f3e8ff",
                accent: "#b298dc",
                crash: "#ff006e",
                win: "#80ed99",
                rocket: "#ffd60a",
            },
            CrashTheme::Aurora => ThemePalette {
                bg_top: "#011627",
                bg_bot: "#082c3a",
                grid: "#1a4d5c",
                line: "#a0ffe6",
                line_glow: "#5eead4",
                fill_top: "#67e8f9",
                text: "#ecfeff",
                accent: "#7ee7d5",
                crash: "#fb7185",
                win: "#bbf7d0",
                rocket: "#fef3c7",
            },
            CrashTheme::Cyberpunk => ThemePalette {
                bg_top: "#0d0221",
                bg_bot: "#330066",
                grid: "#5d2a8e",
                line: "#fffb00",
                line_glow: "#ff00ff",
                fill_top: "#ff006e",
                text: "#f8f8ff",
                accent: "#ff2bd6",
                crash: "#ff003c",
                win: "#39ff14",
                rocket: "#fffb00",
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub bg_top: &'static str,
    pub bg_bot: &'static str,
    pub grid: &'static str,
    pub line: &'static str,
    pub line_glow: &'static str,
    pub fill_top: &'static str,
    pub text: &'static str,
    pub accent: &'static str,
    pub crash: &'static str,
    pub win: &'static str,
    pub rocket: &'static str,
}

#[derive(Debug, Clone)]
pub struct RenderRequest {
    pub theme: CrashTheme,
    pub path: Vec<f64>,
    pub current_multiplier: f64,
    pub status: String,
    pub footer: String,
    pub crashed: bool,
    pub cashed_out: bool,
    pub summary: bool,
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

fn parse_hex_rgba(hex: &str, alpha: u8) -> (u8, u8, u8, u8) {
    let s = hex.trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return (r, g, b, alpha);
        }
    }
    (255, 255, 255, alpha)
}

fn solid_paint(color: Color) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(color),
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
    }
}

static CACHED_FONT: OnceLock<Option<FontVec>> = OnceLock::new();

fn load_system_font() -> Option<&'static FontVec> {
    CACHED_FONT
        .get_or_init(|| {
            let candidates = [
                r"C:\Windows\Fonts\segoeuib.ttf",
                r"C:\Windows\Fonts\arialbd.ttf",
                r"C:\Windows\Fonts\arial.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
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

fn draw_text(
    pixmap: &mut Pixmap,
    text: &str,
    x: f32,
    y: f32,
    size_px: f32,
    rgba: (u8, u8, u8, u8),
    align: TextAlign,
) {
    if let Some(font) = load_system_font() {
        let scale = PxScale::from(size_px);
        let scaled = font.as_scaled(scale);
        let mut total_w = 0.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in text.chars() {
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
        for ch in text.chars() {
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

    // Fallback built-in crisp 5x7 bitmap renderer if no system TTF was found.
    let cell = (size_px / 8.0).max(1.0).round() as i32;
    let chars: Vec<char> = text.chars().collect();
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
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00100, 0b01000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'M' => [0b10001, 0b11011, 0b10101, 0b10001, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        _ => [0, 0, 0, 0, 0, 0, 0],
    }
}

pub fn render_crash_chart_png(req: &RenderRequest) -> anyhow::Result<Vec<u8>> {
    let w = 880_u32;
    let h = 528_u32;
    let wf = w as f32;
    let hf = h as f32;
    let mut pixmap =
        Pixmap::new(w, h).ok_or_else(|| anyhow::anyhow!("Failed to allocate crash pixmap"))?;

    let pal = req.theme.palette();

    // 1. Background vertical gradient
    if let Some(bg_rect) = Rect::from_xywh(0.0, 0.0, wf, hf) {
        if let Some(bg_path) = PathBuilder::from_rect(bg_rect).into() {
            let shader = LinearGradient::new(
                Point::from_xy(0.0, 0.0),
                Point::from_xy(0.0, hf),
                vec![
                    GradientStop::new(0.0, parse_hex(pal.bg_top, 255)),
                    GradientStop::new(1.0, parse_hex(pal.bg_bot, 255)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            );
            if let Some(sh) = shader {
                let paint = Paint {
                    shader: sh,
                    blend_mode: BlendMode::SourceOver,
                    anti_alias: false,
                    force_hq_pipeline: false,
                };
                pixmap.fill_path(&bg_path, &paint, FillRule::Winding, Transform::identity(), None);
            } else {
                pixmap.fill(parse_hex(pal.bg_top, 255));
            }
        }
    }

    // Plot area coordinates
    let left = 76.0_f32;
    let right = wf - 26.0_f32;
    let top = 26.0_f32;
    let bottom = hf - 34.0_f32;
    let plot_w = right - left;
    let plot_h = bottom - top;

    // 2. Grid lines (dashed)
    let mut grid_stroke = Stroke::default();
    grid_stroke.width = 1.0;
    grid_stroke.dash = StrokeDash::new(vec![6.0, 5.0], 0.0);
    let hgrid_paint = solid_paint(parse_hex(pal.grid, 115));
    let vgrid_paint = solid_paint(parse_hex(pal.grid, 75));
    for i in 1..7 {
        let r = i as f32 / 7.0;
        let gy = bottom - plot_h * r;
        let mut pb = PathBuilder::new();
        pb.move_to(left, gy);
        pb.line_to(right, gy);
        if let Some(p) = pb.finish() {
            pixmap.stroke_path(&p, &hgrid_paint, &grid_stroke, Transform::identity(), None);
        }

        let gx = left + plot_w * r;
        let mut pbv = PathBuilder::new();
        pbv.move_to(gx, top);
        pbv.line_to(gx, bottom);
        if let Some(p) = pbv.finish() {
            pixmap.stroke_path(&p, &vgrid_paint, &grid_stroke, Transform::identity(), None);
        }
    }

    // Plot border frame
    if let Some(border_rect) = Rect::from_xywh(left, top, plot_w, plot_h) {
        let bpath = PathBuilder::from_rect(border_rect);
        let mut bs = Stroke::default();
        bs.width = 1.4;
        pixmap.stroke_path(
            &bpath,
            &solid_paint(parse_hex(pal.grid, 210)),
            &bs,
            Transform::identity(),
            None,
        );
    }

    // 3. Trajectory mapping & smoothing
    let raw_path = if req.path.is_empty() {
        vec![1.00]
    } else {
        req.path.clone()
    };
    let peak = raw_path
        .iter()
        .copied()
        .fold(1.0_f64, |acc, v| acc.max(v));
    let ymax = (peak * if req.summary { 1.20 } else { 1.18 }).max(1.20);
    let xmax_logical = ((raw_path.len().saturating_sub(1)).max(1) as f64) * 1.05;

    let map_x = |lx: f64| -> f32 {
        left + ((lx / xmax_logical) as f32).clamp(0.0, 1.0) * plot_w
    };
    let map_y = |ly: f64| -> f32 {
        let norm = ((ly - 1.0) / (ymax - 1.0)).clamp(0.0, 1.0) as f32;
        bottom - norm * plot_h
    };

    let sample_points: Vec<(f32, f32)> = if raw_path.len() < 2 {
        vec![(map_x(0.0), map_y(1.0)), (map_x(0.02), map_y(raw_path[0]))]
    } else {
        let steps = (raw_path.len() * 8).max(120);
        let n_minus_1 = (raw_path.len() - 1) as f64;
        (0..=steps)
            .map(|i| {
                let t = (i as f64 / steps as f64) * n_minus_1;
                let idx = (t.floor() as usize).min(raw_path.len() - 2);
                let frac = t - (idx as f64);
                let yv = raw_path[idx] * (1.0 - frac) + raw_path[idx + 1] * frac;
                (map_x(t), map_y(yv))
            })
            .collect()
    };

    // Translucent area under curve
    if sample_points.len() >= 2 {
        let mut area_pb = PathBuilder::new();
        area_pb.move_to(sample_points[0].0, bottom);
        for &(px, py) in &sample_points {
            area_pb.line_to(px, py);
        }
        area_pb.line_to(sample_points.last().unwrap().0, bottom);
        area_pb.close();
        if let Some(area_path) = area_pb.finish() {
            pixmap.fill_path(
                &area_path,
                &solid_paint(parse_hex(pal.fill_top, 46)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Trajectory stroke + layered glow
    let mut line_pb = PathBuilder::new();
    line_pb.move_to(sample_points[0].0, sample_points[0].1);
    for &(px, py) in &sample_points[1..] {
        line_pb.line_to(px, py);
    }
    let (line_hex, glow_hex) = if req.crashed {
        (pal.crash, "#ff0033")
    } else if req.cashed_out {
        (pal.win, "#33ff66")
    } else {
        (pal.line, pal.line_glow)
    };
    if let Some(line_path) = line_pb.finish() {
        let glow_layers: &[(f32, u8)] = if req.summary {
            &[(14.0, 22), (10.0, 42), (7.0, 72), (4.2, 140)]
        } else {
            &[(11.0, 40), (5.0, 125)]
        };
        for &(gw, ga) in glow_layers {
            let mut st = Stroke::default();
            st.width = gw;
            st.line_cap = LineCap::Round;
            st.line_join = LineJoin::Round;
            pixmap.stroke_path(
                &line_path,
                &solid_paint(parse_hex(glow_hex, ga)),
                &st,
                Transform::identity(),
                None,
            );
        }
        let mut core = Stroke::default();
        core.width = 2.8;
        core.line_cap = LineCap::Round;
        core.line_join = LineJoin::Round;
        pixmap.stroke_path(
            &line_path,
            &solid_paint(parse_hex(line_hex, 255)),
            &core,
            Transform::identity(),
            None,
        );
    }

    // 4. Endpoint rocket / crash orb
    let &(end_x, end_y) = sample_points.last().unwrap();
    let orb_hex = if req.crashed {
        pal.crash
    } else if req.cashed_out {
        pal.win
    } else {
        pal.rocket
    };
    let radii: &[(f32, u8)] = if req.crashed {
        &[(24.0, 145), (16.0, 200), (9.0, 255)]
    } else {
        &[(18.0, 80), (12.0, 145), (6.5, 230)]
    };
    for &(r, a) in radii {
        if let Some(circle) = PathBuilder::from_circle(end_x, end_y, r) {
            pixmap.fill_path(
                &circle,
                &solid_paint(parse_hex(orb_hex, a)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // 5. Chrome & typography
    let mult_str = format!("{:.2}x", req.current_multiplier);
    let text_rgb = parse_hex_rgba(pal.text, 255);
    let wm_rgba = parse_hex_rgba(pal.text, 20);
    let accent_rgba = parse_hex_rgba(pal.accent, 255);
    let footer_rgba = parse_hex_rgba(pal.text, 185);
    let tick_rgba = parse_hex_rgba(pal.text, 215);

    // Watermark centered
    draw_text(
        &mut pixmap,
        &mult_str,
        left + plot_w * 0.5,
        top + plot_h * 0.36,
        96.0,
        wm_rgba,
        TextAlign::Center,
    );

    // Top-left multiplier & status
    draw_text(
        &mut pixmap,
        &mult_str,
        left + 16.0,
        top + 14.0,
        46.0,
        text_rgb,
        TextAlign::Left,
    );
    draw_text(
        &mut pixmap,
        &req.status,
        left + 18.0,
        top + 68.0,
        20.0,
        accent_rgba,
        TextAlign::Left,
    );

    // Y-axis ticks (6 ticks)
    for i in 0..=5 {
        let v = 1.0 + (ymax - 1.0) * (i as f64) / 5.0;
        let ty = map_y(v) - 7.0;
        draw_text(
            &mut pixmap,
            &format!("{v:.2}x"),
            left - 8.0,
            ty,
            13.0,
            tick_rgba,
            TextAlign::Right,
        );
    }

    // Footer bottom-right
    draw_text(
        &mut pixmap,
        &req.footer,
        right - 14.0,
        bottom - 24.0,
        15.0,
        footer_rgba,
        TextAlign::Right,
    );

    pixmap
        .encode_png()
        .map_err(|e| anyhow::anyhow!("PNG encode error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_png_for_all_themes() {
        for (i, theme) in CrashTheme::ALL.iter().enumerate() {
            let req = RenderRequest {
                theme: *theme,
                path: vec![1.00, 1.05, 1.12, 1.25, 1.48, 1.80],
                current_multiplier: 1.80,
                status: "В ПОЛЕТЕ".into(),
                footer: "Ставка: 1.0K · Игрок".into(),
                crashed: i % 3 == 1,
                cashed_out: i % 3 == 2,
                summary: i % 2 == 0,
            };
            let png = render_crash_chart_png(&req).unwrap();
            assert!(png.len() > 2000, "PNG too small for {:?}", theme);
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        }
    }
}
