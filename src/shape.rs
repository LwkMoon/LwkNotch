//! The notch outline: flush with the top edge, rounded bottom corners and
//! optional concave "ears" where it meets the screen edge.
//! The same polygon is used for the window region (what is clickable and
//! blurred) and for drawing, so they always line up.

/// Build the outline in DIPs.
/// `cx` = horizontal center, `top` = top edge (negative while sliding away),
/// `w`/`h` = body size, `r` = bottom corner radius, `ear` = ear radius.
pub fn outline(cx: f32, top: f32, w: f32, h: f32, r: f32, ear: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::with_capacity(64);
    let x0 = cx - w / 2.0;
    let x1 = cx + w / 2.0;
    let bottom = top + h;
    let r = r.min(h / 2.0).min(w / 2.0).max(0.0);
    let ear = ear.min(h / 2.0).max(0.0);
    const SEG: usize = 10;

    let arc = |pts: &mut Vec<(f32, f32)>, ccx: f32, ccy: f32, rad: f32, a0: f32, a1: f32| {
        for i in 0..=SEG {
            let a = (a0 + (a1 - a0) * i as f32 / SEG as f32).to_radians();
            pts.push((ccx + rad * a.cos(), ccy + rad * a.sin()));
        }
    };

    // Left ear (concave), from the top edge down into the left side.
    if ear > 0.5 {
        arc(&mut pts, x0 - ear, top + ear, ear, -90.0, 0.0);
    } else {
        pts.push((x0, top));
    }
    // Bottom-left corner.
    arc(&mut pts, x0 + r, bottom - r, r, 180.0, 90.0);
    // Bottom-right corner.
    arc(&mut pts, x1 - r, bottom - r, r, 90.0, 0.0);
    // Right ear.
    if ear > 0.5 {
        arc(&mut pts, x1 + ear, top + ear, ear, 180.0, 270.0);
    } else {
        pts.push((x1, top));
    }
    pts
}
