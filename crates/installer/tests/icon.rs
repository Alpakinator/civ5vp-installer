//! The program's icon is the top bar's hex with "VP" on it (owner, 2026-12-02): rendered from
//! the same drawing at 512 px into `assets/icon/VP_logo.png`; `scripts/icon.py` makes the
//! Windows `.ico` from it.
//!
//! Run when the hex changes: `cargo test -p civ5vp-installer --test icon -- --ignored`, then
//! `python3 scripts/icon.py`.

use civ5vp_installer::{deco, theme};
use egui_kittest::Harness;

/// The icon's side, in pixels.
const SIDE: u32 = 512;
/// The hex's radius in points, as the top bar draws it; the icon is its height square.
const RADIUS: f32 = deco::TOP_BAND / 2.0;

#[test]
#[ignore = "writes assets/icon/VP_logo.png: run to make the icon again"]
fn the_program_icon_is_the_top_bars_hex() {
    let side = 2.0 * RADIUS;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(side, side))
        .with_pixels_per_point(SIDE as f32 / side)
        .build_ui(move |ui| {
            theme::apply(ui.ctx());
            deco::hex_emblem(ui, ui.max_rect().center(), RADIUS, "VP");
        });
    for _ in 0..4 {
        harness.run();
    }
    // Nothing is drawn outside the hex: the render is clear there. Its colours come
    // premultiplied by their alpha - the edges' gold darkened - and a PNG's are not.
    let mut icon = harness.render().unwrap();
    assert_eq!(icon.dimensions(), (SIDE, SIDE));
    assert_eq!(icon.get_pixel(0, 0)[3], 0, "the corners are clear");
    for pixel in icon.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for c in 0..3 {
            pixel[c] = (u32::from(pixel[c]) * 255 + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |colour| colour.min(255) as u8);
        }
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon/VP_logo.png");
    icon.save(&path).unwrap();
}
