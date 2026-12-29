use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Response, Sense, Stroke, Ui};
use std::sync::Arc;

pub const TEXT: Color32 = Color32::from_rgb(244, 243, 250);
pub const DIM: Color32 = Color32::from_rgba_premultiplied(160, 158, 172, 170);
pub const FAINT: Color32 = Color32::from_rgba_premultiplied(100, 98, 112, 100);

pub fn bold() -> FontFamily { FontFamily::Name("bold".into()) }
pub fn icon_family() -> FontFamily { FontFamily::Name("icon".into()) }
pub fn f(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
pub fn fb(size: f32) -> FontId { FontId::new(size, bold()) }
/// Icon font: thin outlines, except the transport keys and anything switched on.
pub fn icon(glyph: &str, size: f32, lit: bool) -> FontId {
    use crate::icons as ic;
    let solid = matches!(glyph, ic::PLAY | ic::PAUSE | ic::SKIP_BACK | ic::SKIP_FORWARD) || (lit && glyph == ic::HEART);
    FontId::new(size.max(1.0), if solid { FontFamily::Name("solid".into()) } else { icon_family() })
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut d = egui::FontDefinitions::default();
    let mut add = |name: &str, data: egui::FontData| { d.font_data.insert(name.into(), Arc::new(data)); };
    add("sg", egui::FontData::from_static(include_bytes!("../assets/Jakarta-Medium.ttf")));
    add("sgb", egui::FontData::from_static(include_bytes!("../assets/Jakarta-Bold.ttf")));
    add("ph", egui::FontData::from_static(include_bytes!("../assets/Phosphor.ttf")));
    add("phf", egui::FontData::from_static(include_bytes!("../assets/Phosphor-Fill.ttf")));
    // Fallbacks for non-Latin song titles, taken from the system when present.
    let mut fallbacks = Vec::new();
    for (i, path) in [
        "C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/YuGothM.ttc", "C:/Windows/Fonts/malgun.ttf",
        "C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/seguisym.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ].iter().enumerate() {
        if let Some(bytes) = crate::paths::mapped(path) {
            let name = format!("sys{i}");
            d.font_data.insert(name.clone(), Arc::new(egui::FontData::from_static(bytes)));
            fallbacks.push(name);
        }
    }
    let chain = |first: &str, d: &egui::FontDefinitions| {
        let mut v = vec![first.to_string(), "ph".to_string()];
        v.extend(fallbacks.iter().cloned());
        v.extend(d.families[&FontFamily::Proportional].iter().cloned());
        v
    };
    let regular = chain("sg", &d);
    let heavy = chain("sgb", &d);
    d.families.insert(FontFamily::Proportional, regular);
    d.families.insert(bold(), heavy);
    d.families.insert(icon_family(), vec!["ph".into()]);
    d.families.insert(FontFamily::Name("solid".into()), vec!["phf".into()]);
    ctx.set_fonts(d);
}

pub fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.window_fill = Color32::from_rgb(18, 14, 32);
        s.visuals.window_stroke = Stroke::new(1.0, Color32::from_white_alpha(46));
        s.visuals.panel_fill = Color32::TRANSPARENT;
        s.visuals.extreme_bg_color = Color32::from_white_alpha(14);
        s.visuals.selection.bg_fill = Color32::from_white_alpha(50);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_white_alpha(18);
        s.visuals.widgets.inactive.bg_fill = Color32::from_white_alpha(30);
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_white_alpha(40);
        s.visuals.widgets.active.weak_bg_fill = Color32::from_white_alpha(60);
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
    });
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0) as u8)
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// A rounded rectangle filled with a top-to-bottom gradient.
pub fn gradient(ui: &Ui, rect: Rect, radius: f32, top: Color32, bottom: Color32) -> Vec<egui::Pos2> {
    let q = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let nothing = Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::ZERO);
    let r = (radius / rect.width().max(1.0), radius / rect.height().max(1.0));
    crate::gfx::card(ui, egui::TextureId::default(), q, top, bottom, false, nothing, r)
}

/// Slate glass card: the surface every panel in the app is made of.
pub fn glass(ui: &Ui, rect: Rect, radius: u8, opacity: f32) {
    ui.painter().add(egui::epaint::Shadow { offset: [0, 12], blur: 44, spread: 0, color: Color32::from_black_alpha(130) }.as_shape(rect, radius));
    let a = ((opacity * 1.05).min(1.0) * 255.0) as u8;
    let edge = gradient(ui, rect, radius as f32, Color32::from_rgba_unmultiplied(20, 13, 42, a), Color32::from_rgba_unmultiplied(8, 5, 20, a));
    ui.painter().add(egui::Shape::closed_line(edge, Stroke::new(1.2, crate::ui::kit::tone_edge())));
}

/// Light spilling out from around a card.
pub fn halo(ui: &Ui, rect: Rect, radius: f32, color: Color32, strength: f32) {
    for (spread, a) in [(22.0, 0.04), (12.0, 0.07), (5.0, 0.16)] {
        let c = alpha(color, a * strength);
        gradient(ui, rect.expand(spread), radius + spread, c, c);
    }
}

/// A cover as a glowing rounded card, optionally standing on a reflective floor.
pub fn cover_card(ui: &Ui, rect: Rect, tex: Option<egui::TextureId>, radius: f32, glow: Color32, reflect: bool) {
    let r = (radius / rect.width().max(1.0), radius / rect.height().max(1.0));
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let quad = |b: Rect| [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()];
    halo(ui, rect, radius, glow, 1.0);
    let Some(tex) = tex else { gradient(ui, rect, radius, Color32::from_white_alpha(30), Color32::from_white_alpha(10)); return };
    if reflect {
        let below = Rect::from_min_size(pos2(rect.min.x, rect.max.y + rect.height() * 0.025), vec2(rect.width(), rect.height() * 0.45));
        let part = Rect::from_min_max(pos2(0.0, 0.55), pos2(1.0, 1.0));
        crate::gfx::card(ui, tex, quad(below), Color32::from_rgba_premultiplied(56, 56, 56, 70), Color32::TRANSPARENT, true, part, (r.0, r.1 / 0.45));
    }
    let edge = crate::gfx::card(ui, tex, quad(rect), Color32::WHITE, Color32::WHITE, false, whole, r);
    ui.painter().add(egui::Shape::closed_line(edge, Stroke::new(1.0, Color32::from_white_alpha(55))));
}

/// Round see-through button; `framed` ones carry their own disc.
#[allow(clippy::too_many_arguments)]
pub fn round_button(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, c: egui::Pos2, r: f32, icon: &str, framed: bool, lit: Option<Color32>, tip: &str) -> Response {
    let resp = ui.interact(Rect::from_center_size(c, vec2(r, r) * 2.0), ui.scope_id().with(id), Sense::click());
    let h = ui.ctx().animate_bool(resp.id.with("h"), resp.hovered());
    let r = r * if resp.is_pointer_button_down_on() { 0.93 } else { 1.0 + h * 0.05 };
    let p = ui.painter();
    if framed {
        p.circle_filled(c, r, Color32::from_white_alpha(34 + (h * 24.0) as u8));
        p.circle_stroke(c, r, Stroke::new(1.0, Color32::from_white_alpha(60)));
    } else if h > 0.0 {
        p.circle_filled(c, r, Color32::from_white_alpha((h * 26.0) as u8));
    }
    let ink = lit.unwrap_or(Color32::from_white_alpha(if framed { 225 } else { 150 + (h * 100.0) as u8 }));
    p.text(c, Align2::CENTER_CENTER, icon, self::icon(icon, r * if framed { 0.92 } else { 1.2 }, lit.is_some()), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

pub fn clip_text(ui: &Ui, pos: egui::Pos2, anchor: Align2, text: &str, font: FontId, color: Color32, max_w: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = ui.painter().layout_job(job);
    let r = anchor.anchor_size(pos, g.size());
    ui.painter().galley(r.min, g, color);
    r
}

/// A soft dark shadow under laid-out text, so it reads over any background. `k` is its strength.
pub fn text_shadow(p: &egui::Painter, at: egui::Pos2, g: &std::sync::Arc<egui::Galley>, k: f32) {
    if k <= 0.0 { return; }
    let line = g.rows.first().map_or(16.0, |r| r.height());
    // Rings of faint copies add up to a blur, a little below the letters.
    let down = egui::vec2(0.0, line * 0.035 + 0.6);
    for (r, n, a) in [(line * 0.09 + 1.0, 12, 0.022), (line * 0.045 + 0.5, 8, 0.05)] {
        for i in 0..n {
            let turn = i as f32 / n as f32 * std::f32::consts::TAU;
            p.galley_with_override_text_color(at + down + egui::Vec2::angled(turn) * r, g.clone(), alpha(Color32::BLACK, a * k));
        }
    }
}

/// `clip_text` with a shadow, for text straight on the background.
pub fn shadow_text(ui: &Ui, pos: egui::Pos2, anchor: Align2, text: &str, font: FontId, color: Color32, max_w: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(8.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = ui.painter().layout_job(job);
    let r = anchor.anchor_size(pos, g.size());
    text_shadow(ui.painter(), r.min, &g, 1.0);
    ui.painter().galley(r.min, g, color);
    r
}

/// Round icon button centred at `c`.
pub fn icon_btn(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, c: egui::Pos2, size: f32, icon: &str, on: Option<Color32>, tip: &str) -> Response {
    let rect = Rect::from_center_size(c, vec2(size * 1.9, size * 1.9));
    let r = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let t = ui.ctx().animate_bool(r.id.with("h"), r.hovered());
    ui.painter().circle_filled(c, size * 0.95, Color32::from_white_alpha((t * 26.0) as u8));
    let color = on.unwrap_or(mix(Color32::from_rgb(190, 188, 205), Color32::WHITE, t));
    ui.painter().text(c, Align2::CENTER_CENTER, icon, self::icon(icon, size * (1.1 + 0.08 * t), on.is_some()), color);
    if let Some(on) = on { ui.painter().circle_filled(c + vec2(0.0, size * 0.85), 2.0, on); }
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// Horizontal slider drawn as a glowing line. Returns Some(value) while dragged or clicked.
pub fn slider(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, rect: Rect, value: f32, accent: Color32) -> (Response, Option<f32>) {
    let r = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag());
    let y = rect.center().y;
    let hot = r.hovered() || r.dragged();
    let h = if hot { 8.0 } else { 6.0 };
    let bar = Rect::from_min_max(pos2(rect.min.x, y - h / 2.0), pos2(rect.max.x, y + h / 2.0));
    let p = ui.painter();
    p.rect_filled(bar, 4, Color32::from_rgb(38, 27, 72));
    let x = rect.min.x + rect.width() * value.clamp(0.0, 1.0);
    p.rect_filled(Rect::from_min_max(bar.min, pos2(x, bar.max.y)), 4, accent);
    let size = if hot { 9.0 } else { 7.5 };
    p.circle_filled(pos2(x, y), size * 1.7, alpha(accent, 0.3));
    p.circle_filled(pos2(x, y), size * 0.9, Color32::from_rgb(238, 226, 255));
    let out = (r.dragged() || r.clicked() || r.drag_stopped())
        .then(|| r.interact_pointer_pos()).flatten()
        .map(|m| ((m.x - rect.min.x) / rect.width()).clamp(0.0, 1.0));
    (r.on_hover_cursor(egui::CursorIcon::PointingHand), out)
}

pub fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn icon_text(icon: &str, text: &str) -> String { format!("{icon}  {text}") }

/// Three vivid colors pulled from a cover.
pub fn palette(rgba: &[u8]) -> [Color32; 3] {
    let mut bins = [[0f32; 4]; 24];
    for px in rgba.chunks_exact(4).step_by(17) {
        let (r, g, b) = (px[0] as f32, px[1] as f32, px[2] as f32);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max < 40.0 { continue; }
        let sat = (max - min) / max;
        let hsv = egui::ecolor::Hsva::from_srgb([px[0], px[1], px[2]]);
        let w = 0.05 + sat * sat * (max / 255.0);
        let bin = &mut bins[((hsv.h * 24.0) as usize) % 24];
        bin[0] += r * w; bin[1] += g * w; bin[2] += b * w; bin[3] += w;
    }
    let mut order: Vec<usize> = (0..24).filter(|&i| bins[i][3] > 0.0).collect();
    order.sort_by(|&a, &b| bins[b][3].total_cmp(&bins[a][3]));
    let mut picked: Vec<usize> = Vec::new();
    for i in order {
        if picked.iter().all(|&j| { let d = (i as i32 - j as i32).abs(); d.min(24 - d) >= 3 }) { picked.push(i); }
        if picked.len() == 3 { break; }
    }
    let vivid = |c: Color32| {
        let mut h = egui::ecolor::Hsva::from(c);
        // Boost real color, but leave black-and-white covers their silver.
        h.s = h.s.max(((h.s - 0.12) / 0.13).clamp(0.0, 1.0) * 0.62);
        h.v = h.v.max(0.75);
        Color32::from(h)
    };
    let mut out: Vec<Color32> = picked.iter().map(|&i| {
        let b = bins[i];
        vivid(Color32::from_rgb((b[0] / b[3]) as u8, (b[1] / b[3]) as u8, (b[2] / b[3]) as u8))
    }).collect();
    let base = out.first().copied().unwrap_or(Color32::from_rgb(150, 100, 255));
    while out.len() < 3 {
        let mut h = egui::ecolor::Hsva::from(base);
        h.h = (h.h + 0.12 * out.len() as f32) % 1.0;
        out.push(Color32::from(h));
    }
    [out[0], out[1], out[2]]
}

pub fn mix_rgba(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sat(c: Color32) -> f32 { egui::ecolor::Hsva::from(c).s }

    #[test]
    fn covers_set_the_colors() {
        let fill = |px: [u8; 4]| px.repeat(4000);
        // A nearly gray photo stays silver; a red one comes out strongly red.
        for c in palette(&fill([128, 126, 125, 255])) { assert!(sat(c) < 0.15, "{c:?}"); }
        let red = palette(&fill([150, 30, 30, 255]))[0];
        assert!(red.r() > 180 && sat(red) > 0.6, "{red:?}");
        // An all-black cover still gives some light.
        assert!(palette(&fill([0, 0, 0, 255])).iter().all(|c| c.r().max(c.g()).max(c.b()) > 100));
    }
}
