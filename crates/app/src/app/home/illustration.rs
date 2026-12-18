//! Isometric sketches of a single part and a batch on a build plate.

use eframe::egui::{Color32, Painter, Pos2, Shape, Stroke, vec2};

use crate::app::Screen;

pub(super) fn paint(p: &Painter, center: Pos2, screen: Screen, ink: Color32, intro: f32, hover: f32) {
    let origin = center + vec2(0.0, 10.0);
    let project = |x: f32, y: f32| origin + vec2((x - y) * 11.0, (x + y) * 5.5);
    let plate = [project(-3.0, -3.0), project(3.0, -3.0), project(3.0, 3.0), project(-3.0, 3.0)];
    let stroke = Stroke::new(1.0, ink.gamma_multiply(0.42));
    if screen == Screen::Arrange {
        let edge = vec2(0.0, 4.0);
        for i in [1, 2] {
            let (a, b) = (plate[i], plate[i + 1]);
            p.add(Shape::convex_polygon(vec![a, b, b + edge, a + edge], ink.gamma_multiply(0.18), stroke));
        }
        p.add(Shape::convex_polygon(plate.to_vec(), ink.gamma_multiply(0.07), stroke));
    }
    for i in -3..=3 {
        let t = i as f32;
        let grid = Stroke::new(1.0, ink.gamma_multiply(0.16));
        p.line_segment([project(t, -3.0), project(t, 3.0)], grid);
        p.line_segment([project(-3.0, t), project(3.0, t)], grid);
    }

    let lift = 1.0 - intro;
    if screen == Screen::Viewer {
        let base = origin - vec2(0.0, 16.0 * lift.powi(2) + 4.0 * hover);
        spacer(p, base, 34.0, ink);
    } else {
        for y in [-1.5, 1.5] {
            for x in [-2.0, 0.0, 2.0] {
                let height = (16.0 + 3.0 * (x + y)) * lift.powi(2) + 3.0 * hover;
                spacer(p, project(x, y) - vec2(0.0, height), 10.5, ink);
            }
        }
    }
}

fn spacer(p: &Painter, base: Pos2, radius: f32, ink: Color32) {
    let top = base - vec2(0.0, radius * 0.82);
    let point = |i: usize| {
        let a = i as f32 * std::f32::consts::TAU / 6.0;
        vec2(a.cos(), a.sin() * 0.55) * radius
    };
    let stroke = Stroke::new(1.0, ink.gamma_multiply(0.85));
    for (i, shade) in [0.46, 0.26, 0.36].into_iter().enumerate() {
        let (a, b) = (point(i), point(i + 1));
        p.add(Shape::convex_polygon(vec![base + a, base + b, top + b, top + a], ink.gamma_multiply(shade), stroke));
    }
    let face = (0..6).map(|i| top + point(i)).collect();
    p.add(Shape::convex_polygon(face, ink.gamma_multiply(0.15), stroke));
    let hole = vec2(radius * 0.46, radius * 0.24);
    p.add(Shape::ellipse_filled(top, hole, ink.gamma_multiply(0.40)));
    p.add(Shape::ellipse_stroke(top, hole, stroke));
}
