//! The GBackup mark, drawn in code so every size is crisp and no image files
//! are needed at run time.
//!
//! Geometry follows the GWorkshop app-icon template (same as Phosphor): a
//! 1024 canvas, an 824 dark rounded square inset 100 on every side with a 185
//! corner radius, an outer neon ring of radius 310 and an inner ring of
//! radius 190. Here the outer ring is an open arc ending in an arrowhead:
//! data going out and coming back.

const BRAND: [f32; 3] = [64.0, 186.0, 255.0];
const BG: [f32; 3] = [16.0, 18.0, 22.0];

fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let (bx, by) = (b.0 - a.0, b.1 - a.1);
    let h = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    ((px - bx * h).powi(2) + (py - by * h).powi(2)).sqrt()
}

/// Signed distance to a triangle (negative inside).
fn tri_dist(p: (f32, f32), t: [(f32, f32); 3]) -> f32 {
    let d = seg_dist(p, t[0], t[1]).min(seg_dist(p, t[1], t[2])).min(seg_dist(p, t[2], t[0]));
    let side = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let (s0, s1, s2) = (side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0]));
    let inside = (s0 >= 0.0 && s1 >= 0.0 && s2 >= 0.0) || (s0 <= 0.0 && s1 <= 0.0 && s2 <= 0.0);
    if inside { -d } else { d }
}

/// Distance from a point (in 1024 space) to the arrow-arc mark; <= 0 is inside the stroke.
fn mark_dist(x: f32, y: f32) -> f32 {
    const R: f32 = 310.0;
    const HALF: f32 = 15.0;
    let (dx, dy) = (x - 512.0, y - 512.0);
    let r = (dx * dx + dy * dy).sqrt();
    // The arc runs clockwise from -32 degrees round to -98 degrees (294 degrees of sweep).
    let start = (-32.0f32).to_radians();
    let sweep = 294.0f32.to_radians();
    let mut a = dy.atan2(dx) - start;
    while a < 0.0 {
        a += std::f32::consts::TAU;
    }
    let pt = |ang: f32| (512.0 + R * ang.cos(), 512.0 + R * ang.sin());
    let arc = if a <= sweep {
        (r - R).abs()
    } else {
        let (s, e) = (pt(start), pt(start + sweep));
        ((x - s.0).powi(2) + (y - s.1).powi(2)).sqrt().min(((x - e.0).powi(2) + (y - e.1).powi(2)).sqrt())
    } - HALF;
    // Arrowhead at the clockwise end, pointing along the direction of travel.
    let end = start + sweep;
    let e = pt(end);
    let tangent = (-end.sin(), end.cos());
    let radial = (end.cos(), end.sin());
    let tri = [
        (e.0 + tangent.0 * 104.0, e.1 + tangent.1 * 104.0),
        (e.0 + radial.0 * 66.0 - tangent.0 * 8.0, e.1 + radial.1 * 66.0 - tangent.1 * 8.0),
        (e.0 - radial.0 * 66.0 - tangent.0 * 8.0, e.1 - radial.1 * 66.0 - tangent.1 * 8.0),
    ];
    arc.min(tri_dist((x, y), tri))
}

/// Full-colour app icon, RGBA, `size` x `size`.
pub fn render(size: u32) -> Vec<u8> {
    let scale = 1024.0 / size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    // Supersample small sizes so thin strokes stay smooth.
    let ss: u32 = if size >= 512 { 2 } else { 4 };
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) * scale;
                    let c = pixel(x, y);
                    for i in 0..4 {
                        acc[i] += c[i];
                    }
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            for i in 0..3 {
                // Un-premultiply.
                out.push(if a > 0.0 { (acc[i] / n / a).clamp(0.0, 255.0) as u8 } else { 0 });
            }
            out.push((a * 255.0) as u8);
        }
    }
    out
}

/// Premultiplied colour of one sample in 1024 space.
fn pixel(x: f32, y: f32) -> [f32; 4] {
    // Rounded-square plate.
    let (qx, qy) = ((x - 512.0).abs() - (412.0 - 185.0), (y - 512.0).abs() - (412.0 - 185.0));
    let plate = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - 185.0;
    let alpha = smooth(1.0, -1.0, plate);
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let (dx, dy) = (x - 512.0, y - 512.0);
    let r = (dx * dx + dy * dy).sqrt();
    let mut light = 0.0f32; // brand-coloured light
    let mut white = 0.0f32; // hot core

    // Outer arrow-arc: bright core plus two layers of glow.
    let d = mark_dist(x, y);
    let core = smooth(1.5, -1.5, d);
    let dd = d.max(0.0);
    light += core + (-dd / 34.0).exp() * 0.62 + (-dd / 120.0).exp() * 0.09;
    white += smooth(-3.0, -13.0, d) * 0.55;

    // Inner ring and softly lit disc.
    let ring = (r - 190.0).abs() - 5.0;
    light += smooth(1.5, -1.5, ring) * 0.55 + (-ring.max(0.0) / 22.0).exp() * 0.22;
    if r < 190.0 {
        light += 0.30 * (1.0 - (r / 190.0).powi(2) * 0.55);
    }

    let light = light.min(1.6);
    let mut c = [0.0f32; 4];
    for i in 0..3 {
        let v = BG[i] + BRAND[i] * light.min(1.0) + (255.0 - BRAND[i]) * (white + (light - 1.0).max(0.0) * 0.6);
        c[i] = v.clamp(0.0, 255.0) * alpha;
    }
    c[3] = alpha;
    c
}

/// Single-colour mark for the menu bar / system tray (black with alpha; the
/// system tints it to match light or dark mode).
pub fn render_template(size: u32) -> Vec<u8> {
    // The mark alone, scaled up to fill the icon.
    let scale = 760.0 / size as f32;
    let offset = 512.0 - 380.0;
    let ss = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut cov = 0.0;
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = offset + (px as f32 + (sx as f32 + 0.5) / ss as f32) * scale;
                    let y = offset + (py as f32 + (sy as f32 + 0.5) / ss as f32) * scale;
                    // Thicker stroke and a solid centre dot read better at 22 points.
                    let r = ((x - 512.0).powi(2) + (y - 512.0).powi(2)).sqrt();
                    if mark_dist(x, y) < 22.0 || r < 120.0 {
                        cov += 1.0;
                    }
                }
            }
            out.extend_from_slice(&[0, 0, 0, (cov / (ss * ss) as f32 * 255.0) as u8]);
        }
    }
    out
}
