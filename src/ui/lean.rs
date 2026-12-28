//! Leans a side panel inward: what was painted flat is redrawn in perspective, its inner edge
//! farther away, and the pointer is led back to the flat spot it points at.
use eframe::egui::{self, Mesh, Pos2, Rect, Shape, Ui, epaint::Vertex, pos2};

#[derive(Clone, Copy, Debug)]
pub struct Lean { rect: Rect, inner_right: bool, k: f32 }

impl Lean {
    /// `amount` runs from 0 (flat) to 1. `inner_right`: the middle of the window is to its right.
    pub fn new(rect: Rect, inner_right: bool, amount: f32) -> Self {
        // A thin panel turned as far as a wide one would look bent.
        Lean { rect, inner_right, k: 0.066 * (rect.width() / 230.0).clamp(0.3, 1.25) * amount }
    }
    /// How tall things at `x` are drawn, compared to flat.
    fn size(&self, x: f32) -> f32 {
        let u = ((x - self.rect.min.x) / self.rect.width().max(1.0)).clamp(0.0, 1.0);
        1.0 - self.k * if self.inner_right { u } else { 1.0 - u }
    }
    pub fn map(&self, p: Pos2) -> Pos2 { pos2(p.x, self.rect.center().y + (p.y - self.rect.center().y) * self.size(p.x)) }
    /// The flat spot behind a point on the leaning panel; `None` off the panel. `reach` widens it sideways.
    pub fn back(&self, p: Pos2, reach: f32) -> Option<Pos2> {
        if p.x < self.rect.min.x - reach || p.x > self.rect.max.x + reach { return None; }
        let y = self.rect.center().y + (p.y - self.rect.center().y) / self.size(p.x);
        self.rect.y_range().contains(y).then_some(pos2(p.x, y))
    }
}

/// Where the shapes painted from now on start.
pub fn mark(ui: &Ui) -> usize { ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).all_entries().count()) }

/// Redraw everything painted on this layer since `from`, leaning.
pub fn apply(ui: &Ui, from: usize, lean: &Lean) {
    if lean.k < 1e-4 { return; }
    let ctx = ui.ctx().clone();
    let shapes: Vec<egui::epaint::ClippedShape> = ctx.graphics_mut(|g| {
        let list = g.entry(ui.layer_id());
        let shapes: Vec<_> = list.all_entries().skip(from).cloned().collect();
        for i in 0..shapes.len() { list.reset_shape(egui::layers::ShapeIdx(from + i)); }
        shapes
    });
    let everywhere = ui.painter().with_clip_rect(ctx.content_rect());
    for prim in ctx.tessellate(shapes, ctx.pixels_per_point()) {
        if let egui::epaint::Primitive::Mesh(mesh) = prim.primitive {
            // Cut to size while still flat: a leaning panel can't be cut by an upright rectangle.
            let mut mesh = cut(mesh, prim.clip_rect);
            for v in &mut mesh.vertices { v.pos = lean.map(v.pos); }
            if !mesh.indices.is_empty() { everywhere.add(Shape::mesh(mesh)); }
        }
    }
}

/// The part of a mesh inside `r`.
fn cut(mesh: Mesh, r: Rect) -> Mesh {
    if mesh.vertices.iter().all(|v| r.contains(v.pos)) { return mesh; }
    let mut out = Mesh { indices: Vec::with_capacity(mesh.indices.len()), vertices: mesh.vertices, texture_id: mesh.texture_id };
    // (distance inside each edge, positive is in)
    let sides: [fn(Pos2, Rect) -> f32; 4] = [|p, r| p.x - r.min.x, |p, r| r.max.x - p.x, |p, r| p.y - r.min.y, |p, r| r.max.y - p.y];
    for t in mesh.indices.chunks_exact(3) {
        let v: Vec<Vertex> = t.iter().map(|&i| out.vertices[i as usize]).collect();
        if v.iter().all(|v| r.contains(v.pos)) { out.indices.extend_from_slice(t); continue; }
        if sides.iter().any(|s| v.iter().all(|v| s(v.pos, r) <= 0.0)) { continue; }
        let mut poly = v;
        for side in sides {
            let mut kept = Vec::with_capacity(poly.len() + 1);
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                let (da, db) = (side(a.pos, r), side(b.pos, r));
                if da >= 0.0 { kept.push(a); }
                if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
                    let k = da / (da - db);
                    kept.push(Vertex { pos: a.pos.lerp(b.pos, k), uv: a.uv.lerp(b.uv, k), color: crate::theme::mix_rgba(a.color, b.color, k) });
                }
            }
            poly = kept;
        }
        let first = out.vertices.len() as u32;
        for i in 1..(poly.len() as u32).saturating_sub(1) { out.indices.extend([first, first + i, first + i + 1]); }
        out.vertices.extend(poly);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, vec2};
    #[test]
    fn a_click_lands_on_what_is_seen() {
        for inner_right in [true, false] {
            let l = Lean::new(Rect::from_min_size(pos2(10.0, 80.0), vec2(300.0, 700.0)), inner_right, 1.0);
            for p in [pos2(12.0, 90.0), pos2(300.0, 770.0), pos2(150.0, 430.0)] {
                assert!((l.back(l.map(p), 0.0).unwrap() - p).length() < 0.01);
            }
            assert!(l.back(pos2(150.0, 40.0), 0.0).is_none() && l.back(pos2(400.0, 400.0), 0.0).is_none());
        }
        // The inner edge is the shorter one, and flat is flat.
        let l = Lean::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(230.0, 100.0)), true, 1.0);
        assert!(l.map(pos2(230.0, 0.0)).y > 3.0 && l.map(pos2(0.0, 0.0)).y == 0.0);
        assert_eq!(Lean::new(l.rect, true, 0.0).map(pos2(230.0, 7.0)), pos2(230.0, 7.0));
    }

    #[test]
    fn meshes_are_cut_to_their_window() {
        let mut m = Mesh::default();
        m.add_colored_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0)), Color32::WHITE);
        let r = Rect::from_min_size(pos2(20.0, 30.0), vec2(40.0, 200.0));
        let c = cut(m, r);
        let area: f32 = c.indices.chunks_exact(3).map(|t| {
            let [a, b, c] = [0, 1, 2].map(|i| c.vertices[t[i] as usize].pos);
            assert!([a, b, c].iter().all(|p| r.expand(0.01).contains(*p)));
            ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
        }).sum();
        assert!((area - 40.0 * 70.0).abs() < 0.5, "{area}");
    }
}
