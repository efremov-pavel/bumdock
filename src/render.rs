//! Геометрия дока (горизонтального и вертикального) и отрисовка кадра в BGRA.

use crate::config::{Config, Edge};
use crate::{Kind, Slot};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Transform,
};

pub struct Metrics {
    pub base: f32,
    pub spacing: f32,
    pub pad: f32,
    /// Толщина панели (поперёк края) — постоянная, не зависит от увеличения.
    pub thick: f32,
    pub win_w: i32,
    pub win_h: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

pub fn horizontal(edge: Edge) -> bool {
    matches!(edge, Edge::Bottom | Edge::Top)
}

/// Ширина элемента вдоль дока: разделитель занимает меньше места.
fn factor(slot: &Slot) -> f32 {
    match slot.kind {
        Kind::Separator => 0.34,
        _ => 1.0,
    }
}

/// Ширина ячейки разделителя: плюс расширяет отступ, минус — сжимает.
fn sep_side(base: f32, cfg: &Config) -> f32 {
    let min_side = cfg.sep_thick as f32 + 4.0;
    (base * 0.34 + cfg.sep_pad as f32 * 2.0).max(min_side)
}

/// Промежуток после элемента: рядом с разделителем на него влияет «Отступы».
fn gap_after(cfg: &Config, slots: &[Slot], index: usize, spacing: f32) -> f32 {
    let near_sep = slots.get(index).map(|s| s.kind == Kind::Separator).unwrap_or(false)
        || slots
            .get(index + 1)
            .map(|s| s.kind == Kind::Separator)
            .unwrap_or(false);
    let extra = if near_sep { cfg.sep_pad as f32 } else { 0.0 };
    let min_gap = if near_sep { 2.0 } else { 0.0 };
    (spacing + extra).max(min_gap)
}
/// Панель растягивается только вдоль края; по толщине постоянна. Размер окна
/// считается по «спокойной» раскладке, поэтому при наведении панель не меняется.
/// Панель растягивается вдоль края по мере увеличения иконок; по толщине
/// постоянна. Отступы по краям при этом не меняются.
pub fn metrics(cfg: &Config, slots: &[Slot], scales: &[f32]) -> Metrics {
    let base = cfg.icon_size as f32;
    let spacing = base * cfg.spacing.max(0.0);
    let pad = cfg.pad_x as f32;
    let n = slots.len();

    let mut along = pad * 2.0;
    for (i, (slot, s)) in slots.iter().zip(scales).enumerate() {
        let side = if slot.kind == Kind::Separator {
            sep_side(base, cfg)
        } else {
            base * factor(slot) * s.max(1.0)
        };
        along += side;
        if i + 1 < n {
            along += gap_after(cfg, slots, i, spacing);
        }
    }
    if n == 0 {
        along += base;
    }

    let thick = cfg.pad_y as f32 * 2.0 + base;
    let headroom = base * (cfg.magnify.max(1.0) - 1.0) + cfg.pad_y as f32 + 8.0;

    let (win_w, win_h) = if horizontal(cfg.edge) {
        (along, thick + headroom)
    } else {
        (thick + headroom, along)
    };

    Metrics {
        base,
        spacing,
        pad,
        thick,
        win_w: win_w.ceil() as i32,
        win_h: win_h.ceil() as i32,
    }
}

/// Панель прижата к краю экрана; окно вокруг неё больше на запас под иконки.
pub fn bg_rect(cfg: &Config, m: &Metrics) -> Rect {
    match cfg.edge {
        Edge::Bottom => Rect { x: 0.0, y: m.win_h as f32 - m.thick, w: m.win_w as f32, h: m.thick },
        Edge::Top => Rect { x: 0.0, y: 0.0, w: m.win_w as f32, h: m.thick },
        Edge::Left => Rect { x: 0.0, y: 0.0, w: m.thick, h: m.win_h as f32 },
        Edge::Right => Rect { x: m.win_w as f32 - m.thick, y: 0.0, w: m.thick, h: m.win_h as f32 },
    }
}

/// Прямоугольники иконок. `shift` сдвигает содержимое вдоль дока, чтобы иконка
/// под курсором оставалась на месте, а само окно при этом не двигалось.
/// Прямоугольники иконок. Позиции всегда берутся из «спокойной» раскладки, а
/// увеличенная иконка растёт вокруг центра своего места — панель и отступы
/// по краям при этом не меняются.
pub fn icon_rects(cfg: &Config, slots: &[Slot], scales: &[f32], _shift: f32) -> Vec<Rect> {
    let m = metrics(cfg, slots, scales);
    let bg = bg_rect(cfg, &m);
    let mut along_pos = m.pad;

    let mut out = Vec::with_capacity(slots.len());
    for (i, (slot, s)) in slots.iter().zip(scales).enumerate() {
        let side = if slot.kind == Kind::Separator {
            sep_side(m.base, cfg)
        } else {
            m.base * factor(slot) * s.max(1.0)
        };
        let rect = match cfg.edge {
            Edge::Bottom => Rect {
                x: along_pos,
                y: bg.bottom() - cfg.pad_y as f32 - side,
                w: side,
                h: side,
            },
            Edge::Top => Rect {
                x: along_pos,
                y: bg.y + cfg.pad_y as f32,
                w: side,
                h: side,
            },
            Edge::Left => Rect {
                x: bg.x + cfg.pad_y as f32,
                y: along_pos,
                w: side,
                h: side,
            },
            Edge::Right => Rect {
                x: bg.right() - cfg.pad_y as f32 - side,
                y: along_pos,
                w: side,
                h: side,
            },
        };
        out.push(rect);
        along_pos += side + gap_after(cfg, slots, i, m.spacing);
    }
    out
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    if r <= 0.01 {
        let mut pb = PathBuilder::new();
        pb.move_to(x, y);
        pb.line_to(x + w, y);
        pb.line_to(x + w, y + h);
        pb.line_to(x, y + h);
        pb.close();
        return pb.finish();
    }
    let k = 0.5522 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw_icon(pixmap: &mut Pixmap, pix: &Pixmap, rect: Rect) {
    let sx = rect.w / pix.width() as f32;
    let sy = rect.h / pix.height() as f32;
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bicubic,
    };
    let tw = rect.w.round().max(1.0) as u32;
    let th = rect.h.round().max(1.0) as u32;
    if let Some(mut scaled) = Pixmap::new(tw, th) {
        scaled.draw_pixmap(0, 0, pix.as_ref(), &paint, Transform::from_scale(sx, sy), None);
        let blit = PixmapPaint {
            opacity: 1.0,
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Nearest,
        };
        pixmap.draw_pixmap(
            rect.x.round() as i32,
            rect.y.round() as i32,
            scaled.as_ref(),
            &blit,
            Transform::identity(),
            None,
        );
    }
}

fn slot_under(bg: Rect, cfg: &Config, rects: &[Rect], index: usize) -> Rect {
    // «зазор» на месте будущей вставки
    // зазор ставим на левую границу элемента с индексом `index`
    let edge = if index < rects.len() {
        if horizontal(cfg.edge) {
            rects[index].x
        } else {
            rects[index].y
        }
    } else if let Some(last) = rects.last() {
        if horizontal(cfg.edge) {
            last.right()
        } else {
            last.bottom()
        }
    } else {
        bg.x
    };
    let thickness = (cfg.icon_size as f32 * 0.14).max(4.0);
    if horizontal(cfg.edge) {
        Rect {
            x: edge - thickness / 2.0,
            y: bg.y + cfg.pad_y as f32,
            w: thickness,
            h: bg.h - cfg.pad_y as f32 * 2.0,
        }
    } else {
        Rect {
            x: bg.x + cfg.pad_y as f32,
            y: edge - thickness / 2.0,
            w: bg.w - cfg.pad_y as f32 * 2.0,
            h: thickness,
        }
    }
}

/// Возвращает кадр в BGRA (предумноженная альфа) и размеры окна.
/// `drag` — (индекс перетаскиваемого элемента, координаты курсора в окне).
/// `drop_at` — индекс, перед которым появится зазор при перетаскивании файла.
pub fn render_frame(
    cfg: &Config,
    slots: &[Slot],
    scales: &[f32],
    shift: f32,
    _drag: Option<(usize, f32, f32)>,
    drop_at: Option<usize>,
    bin_full: bool,
    running: &[bool],
    offsets: &[f32],
) -> Option<(Vec<u8>, u32, u32)> {
    let m = metrics(cfg, slots, scales);
    if m.win_w <= 0 || m.win_h <= 0 {
        return None;
    }

    let mut pixmap = Pixmap::new(m.win_w as u32, m.win_h as u32)?;
    let bg = bg_rect(cfg, &m);

    let radius = m.thick * (cfg.radius.min(50) as f32 / 100.0);
    if let Some(path) = rounded_rect(bg.x, bg.y, bg.w, bg.h, radius) {
        let (r, g, b) = cfg.theme.rgb();
        let mut fill = Paint::default();
        fill.set_color(Color::from_rgba8(r, g, b, cfg.opacity));
        fill.anti_alias = true;
        pixmap.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
    }

    let rects = icon_rects(cfg, slots, scales, shift);
    // анимация перестановки: сдвигаем иконки от прежних позиций
    let mut rects = rects;
    for (i, r) in rects.iter_mut().enumerate() {
        let off = offsets.get(i).copied().unwrap_or(0.0);
        if horizontal(cfg.edge) {
            r.x += off;
        } else {
            r.y += off;
        }
    }

    // зазор при перетаскивании файла из проводника
    if let Some(index) = drop_at {
        let gap = slot_under(bg, cfg, &rects, index);
        if let Some(path) = rounded_rect(gap.x, gap.y, gap.w, gap.h, gap.w.min(gap.h) / 2.0) {
            let mut p = Paint::default();
            p.set_color(Color::from_rgba8(5, 156, 147, 170));
            p.anti_alias = true;
            pixmap.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    for (i, (slot, rect)) in slots.iter().zip(rects.iter()).enumerate() {
        // перетаскиваемая иконка видна и в ряду (как и предпросмотр нового элемента)
        match slot.kind {
            Kind::Separator => {}
            Kind::Trash => {
                let pix = if bin_full {
                    slot.pix_full.as_ref().or(slot.pix.as_ref())
                } else {
                    slot.pix.as_ref()
                };
                if let Some(pix) = pix {
                    draw_icon(&mut pixmap, pix, *rect);
                }
            }
            Kind::App => {
                if running.get(i).copied().unwrap_or(false) {
                    draw_running_dot(&mut pixmap, cfg, *rect, bg, i, slots.len());
                }
                if let Some(pix) = &slot.pix {
                    draw_icon(&mut pixmap, pix, *rect);
                }
            }
        }
    }

    // разделители рисуем поверх иконок, чтобы линия не пряталась при сильном сжатии
    for (slot, rect) in slots.iter().zip(rects.iter()) {
        if slot.kind != Kind::Separator {
            continue;
        }
        let alpha = (cfg.sep_alpha.min(100) as f32 / 100.0 * 255.0) as u8;
        let color = Color::from_rgba8(
            (cfg.sep_color >> 16) as u8,
            (cfg.sep_color >> 8) as u8,
            cfg.sep_color as u8,
            alpha,
        );
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let thickness = (cfg.sep_thick.clamp(1, 12)) as f32;
        let pad = cfg.pad_y as f32;
        let (x, y, w, h) = if horizontal(cfg.edge) {
            let inner = (bg.h - pad * 2.0).max(8.0);
            let len = inner * 0.78;
            (
                rect.x + rect.w * 0.5 - thickness / 2.0,
                bg.y + pad + (inner - len) / 2.0,
                thickness,
                len,
            )
        } else {
            let inner = (bg.w - pad * 2.0).max(8.0);
            let len = inner * 0.78;
            (
                bg.x + pad + (inner - len) / 2.0,
                rect.y + rect.h * 0.5 - thickness / 2.0,
                len,
                thickness,
            )
        };
        if let Some(path) = rounded_rect(x, y, w, h, thickness / 2.0) {
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    let data = pixmap.data();
    let mut bgra = Vec::with_capacity(data.len());
    for px in data.chunks_exact(4) {
        bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    Some((bgra, m.win_w as u32, m.win_h as u32))
}

/// Точка «приложение открыто» под иконкой (как в эталонном доке: 8% диаметра иконки).
fn draw_running_dot(
    pixmap: &mut tiny_skia::Pixmap,
    cfg: &crate::config::Config,
    rect: Rect,
    panel: Rect,
    index: usize,
    count: usize,
) {
    use crate::config::Edge;
    use tiny_skia::{Color, FillRule, Paint, PathBuilder, Transform};

    let d = (rect.w * 0.08).clamp(3.0, 9.0);
    let r = d / 2.0;
    // точка по центру промежутка между краем иконки и краем панели
    let (cx, cy) = match cfg.edge {
        Edge::Bottom => (
            rect.x + rect.w / 2.0,
            (rect.y + rect.h + panel.bottom()) / 2.0,
        ),
        Edge::Top => (rect.x + rect.w / 2.0, (rect.y + panel.y) / 2.0),
        Edge::Left => ((rect.x + panel.x) / 2.0, rect.y + rect.h / 2.0),
        Edge::Right => (
            (rect.x + rect.w + panel.right()) / 2.0,
            rect.y + rect.h / 2.0,
        ),
    };
    let _ = (index, count);
    let (cr, cg, cb, ca) = match cfg.indicator {
        crate::config::Indicator::None => return,
        crate::config::Indicator::White => (255u8, 255u8, 255u8, 215u8),
        crate::config::Indicator::Black => (0u8, 0u8, 0u8, 170u8),
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(cr, cg, cb, ca));
    paint.anti_alias = true;
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}
