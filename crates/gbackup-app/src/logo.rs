//! The GBackup mark, drawn in code so every size is crisp and no image files
//! are needed at run time. `assets/icon.svg` is the same drawing as a master.
//!
//! It follows the GWorkshop icon standard: a 1024 canvas whose rounded square
//! fills 902 (88 %) on Windows and Linux and 824 (Apple's grid) on the Mac,
//! centred. The mark is the family's round "G", with its top
//! end turned into an arrow coming back round: what was saved, brought back.

const WHITE: [f32; 3] = [236.0, 238.0, 242.0];
const BLUE: [f32; 3] = [64.0, 186.0, 255.0];

const CX: f32 = 512.0;
const CY: f32 = 524.0;
const R: f32 = 218.0;
const HALF: f32 = 49.0;
/// The G's arc runs clockwise from the right-hand point round to here.
const END_DEG: f32 = -74.0;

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

/// Distance to the letter G (arc plus bar, round ends); <= 0 is inside.
fn g_dist(x: f32, y: f32) -> f32 {
    let (dx, dy) = (x - CX, y - CY);
    let r = (dx * dx + dy * dy).sqrt();
    let sweep = (360.0 + END_DEG).to_radians();
    let mut a = dy.atan2(dx);
    if a < 0.0 {
        a += std::f32::consts::TAU;
    }
    let end = END_DEG.to_radians();
    let arc = if a <= sweep {
        (r - R).abs()
    } else {
        let (s, e) = ((CX + R, CY), (CX + R * end.cos(), CY + R * end.sin()));
        ((x - s.0).powi(2) + (y - s.1).powi(2)).sqrt().min(((x - e.0).powi(2) + (y - e.1).powi(2)).sqrt())
    };
    let bar = seg_dist((x, y), (CX + R * 0.17, CY), (CX + R, CY));
    arc.min(bar) - HALF
}

/// Distance to the arrowhead on the G's top end; <= 0 is inside.
fn arrow_dist(x: f32, y: f32) -> f32 {
    let end = END_DEG.to_radians();
    let e = (CX + R * end.cos(), CY + R * end.sin());
    let tangent = (-end.sin(), end.cos());
    let radial = (end.cos(), end.sin());
    let tri = [
        (e.0 + tangent.0 * 150.0, e.1 + tangent.1 * 150.0),
        (e.0 + radial.0 * 112.0 - tangent.0 * 8.0, e.1 + radial.1 * 112.0 - tangent.1 * 8.0),
        (e.0 - radial.0 * 112.0 - tangent.0 * 8.0, e.1 - radial.1 * 112.0 - tangent.1 * 8.0),
    ];
    // Rounded corners.
    tri_dist((x, y), tri) - 13.0
}

fn supersampled(size: u32, sample: impl Fn(f32, f32) -> [f32; 4]) -> Vec<u8> {
    let scale = 1024.0 / size as f32;
    let ss: u32 = if size >= 512 { 2 } else { 4 };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = sample((px as f32 + (sx as f32 + 0.5) / ss as f32) * scale, (py as f32 + (sy as f32 + 0.5) / ss as f32) * scale);
                    for i in 0..4 {
                        acc[i] += c[i];
                    }
                }
            }
            let n = (ss * ss) as f32;
            let a = acc[3] / n;
            for i in 0..3 {
                out.push(if a > 0.0 { (acc[i] / n / a).clamp(0.0, 255.0) as u8 } else { 0 });
            }
            out.push((a * 255.0) as u8);
        }
    }
    out
}

/// Full-colour app icon, RGBA, `size` x `size`.
pub fn render(size: u32) -> Vec<u8> {
    supersampled(size, pixel)
}

/// The same icon on Apple's grid, for the Mac app bundle: the rounded square
/// fills 824 of 1024, the size of the other icons in the Dock.
#[allow(dead_code)] // used by examples/mkicon.rs; the app itself shows its bundle's icon
pub fn render_mac(size: u32) -> Vec<u8> {
    let grow = |v: f32| 512.0 + (v - 512.0) * 902.0 / 824.0;
    supersampled(size, move |x, y| pixel(grow(x), grow(y)))
}

/// Premultiplied colour of one sample in 1024 space.
fn pixel(x: f32, y: f32) -> [f32; 4] {
    // Rounded-square plate: 902 across, corner radius 203.
    const HALF_PLATE: f32 = 451.0;
    const CORNER: f32 = 203.0;
    let (qx, qy) = ((x - 512.0).abs() - (HALF_PLATE - CORNER), (y - 512.0).abs() - (HALF_PLATE - CORNER));
    let plate = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - CORNER;
    let alpha = smooth(1.0, -1.0, plate);
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    // Background: a soft top-to-bottom shade with a thin lighter rim.
    let t = ((y - 61.0) / 902.0).clamp(0.0, 1.0);
    let mut c = [38.0 + (20.0 - 38.0) * t, 42.0 + (22.0 - 42.0) * t, 50.0 + (26.0 - 50.0) * t];
    let rim = smooth(-6.0, -3.5, plate);
    for (v, edge) in c.iter_mut().zip([60.0, 65.0, 75.0]) {
        *v += (edge - *v) * rim;
    }
    // Blue haze behind the arrow.
    let ad = arrow_dist(x, y);
    let haze = (-ad.max(0.0) / 70.0).exp() * 0.42;
    for (v, b) in c.iter_mut().zip(BLUE) {
        *v += (b - *v) * haze;
    }
    // The G, then the arrow on top of it.
    let g = smooth(1.2, -1.2, g_dist(x, y));
    for (v, w) in c.iter_mut().zip(WHITE) {
        *v += (w - *v) * g;
    }
    let arrow = smooth(1.2, -1.2, ad);
    for (v, b) in c.iter_mut().zip(BLUE) {
        *v += (b - *v) * arrow;
    }
    [c[0] * alpha, c[1] * alpha, c[2] * alpha, alpha]
}

/// Single-colour mark for the menu bar / system tray (black with alpha; the
/// system tints it to match light or dark mode).
pub fn render_template(size: u32) -> Vec<u8> {
    // The mark alone, with a little room round it so it sits in the menu bar
    // at the size of its neighbours and not edge to edge.
    let span = 830.0;
    let (ox, oy) = (CX - span / 2.0 + 10.0, CY - span / 2.0 - 30.0);
    supersampled(size, move |x, y| {
        let (mx, my) = (ox + x / 1024.0 * span, oy + y / 1024.0 * span);
        let inside = g_dist(mx, my) <= 0.0 || arrow_dist(mx, my) <= 0.0;
        if inside { [0.0, 0.0, 0.0, 1.0] } else { [0.0; 4] }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_rounded_square_has_the_size_each_system_expects() {
        let across = |rgba: Vec<u8>| rgba[512 * 1024 * 4..][..1024 * 4].chunks(4).filter(|p| p[3] > 127).count();
        assert_eq!(across(super::render(1024)), 902);
        assert_eq!(across(super::render_mac(1024)), 824);
    }
}
