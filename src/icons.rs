//! Icônes dessinées en vectoriel. Les polices embarquées par egui n'ont pas
//! de symboles (⏺, ⟳, 🗑 s'affichaient en carrés) et les polices d'emojis
//! pèseraient environ 2 Mo : on dessine plutôt dans un atome de bouton.

use egui::{Atom, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

pub type Draw = fn(&Painter, Rect, Color32);

pub const SIZE: f32 = 14.0;

/// Atome d'icône à placer dans un bouton : `Button::new((icon(trash), "Supprimer"))`.
pub fn icon<'a>(draw: Draw) -> Atom<'a> {
    Atom::paint(Vec2::splat(SIZE), move |ui, args| {
        draw(ui.painter(), args.rect, args.fallback_text_color);
    })
}

/// Point rouge « enregistrement ».
pub fn record(p: &Painter, r: Rect, _c: Color32) {
    p.circle_filled(r.center(), r.width() * 0.36, Color32::from_rgb(0xef, 0x44, 0x44));
}

/// Flèche circulaire dans le sens horaire.
pub fn refresh(p: &Painter, r: Rect, c: Color32) {
    let center = r.center();
    let radius = r.width() * 0.34;
    let stroke = Stroke::new(1.6, c);
    // l'angle croît dans le sens horaire (y vers le bas) ; ouverture en haut à droite
    let (a0, a1) = (-0.20 * std::f32::consts::PI, 1.38 * std::f32::consts::PI);
    let at = |a: f32| center + radius * vec2(a.cos(), a.sin());
    let pts: Vec<Pos2> = (0..=24).map(|k| at(a0 + (a1 - a0) * k as f32 / 24.0)).collect();
    p.line(pts, stroke);
    // pointe à l'extrémité, orientée selon la tangente
    let end = at(a1);
    let tangent = vec2(-a1.sin(), a1.cos());
    let normal = vec2(a1.cos(), a1.sin());
    let s = r.width() * 0.2;
    p.add(Shape::convex_polygon(
        vec![end + tangent * s, end + normal * s * 0.9, end - normal * s * 0.9],
        c,
        Stroke::NONE,
    ));
}

/// Corbeille.
pub fn trash(p: &Painter, r: Rect, c: Color32) {
    let stroke = Stroke::new(1.4, c);
    let (l, t, w, h) = (r.left(), r.top(), r.width(), r.height());
    let x = |f: f32| l + f * w;
    let y = |f: f32| t + f * h;
    // couvercle et poignée
    p.line_segment([pos2(x(0.12), y(0.24)), pos2(x(0.88), y(0.24))], stroke);
    p.line(vec![pos2(x(0.38), y(0.24)), pos2(x(0.40), y(0.10)), pos2(x(0.60), y(0.10)), pos2(x(0.62), y(0.24))], stroke);
    // cuve
    p.line(vec![pos2(x(0.22), y(0.30)), pos2(x(0.28), y(0.92)), pos2(x(0.72), y(0.92)), pos2(x(0.78), y(0.30))], stroke);
    // rainures
    for f in [0.42, 0.58] {
        p.line_segment([pos2(x(f), y(0.40)), pos2(x(f), y(0.80))], Stroke::new(1.1, c));
    }
}
