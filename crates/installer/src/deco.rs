//! The painted components: backdrop, top bar, panels, headings, rules, progress, and the
//! widgets egui would otherwise draw for itself.
//!
//! The look is the Vox Populi Civilopedia's Civ V style (`docs/ui-reference/visual-language.md`):
//! rounded boxes in a 2 px gold rim lit from straight above, see-through navy panels over the
//! game's own main-menu painting, a corner fan in each panel's top corners, and section
//! headings in warm gold with a rule running on from the name. The painting, the fans
//! and a card's ring and glass are the game's, read from the player's installation at runtime
//! (`game_art`, ADR-0012); everything else here is painted in code.
//!
//! Presentation only: these functions lay out and paint, and decide nothing.

use std::sync::Arc;

use egui::emath::GuiRounding as _;
use egui::{Color32, Pos2, Rect, Shape, Stroke, pos2, vec2};

use crate::theme;

/// Page margin either side of the window, and below the last panel.
pub const PAGE_MARGIN: i8 = 20;
/// Internal padding of a framed panel.
const PANEL_PADDING: i8 = 10;
/// How wide a rim is.
pub const RIM: f32 = 2.0;
/// How far down a rim passes from its top tone to its side tone, and up from its bottom tone.
pub const RIM_PASS: f32 = 10.0;
/// A corner fan's size, from the rim's outer corner: the Civilopedia's `--civ5-fan`, 36 px
/// since it grew them (24 px before 2026-11-30).
pub const FAN: f32 = 36.0;
/// The corner radius of every box: panels, buttons, fields.
const RADIUS: f32 = 6.0;
/// The band of the top bar: from the top of its upper rule to the foot of its lower one. The
/// tile is exactly this tall, its points on the two rules: nothing of it stands out of the bar
/// (owner, 2026-12-01, after a tile twice as tall whose points overhung both).
pub const TOP_BAND: f32 = 38.0;
/// The top bar's height on the page: the band, and nothing above or below it.
pub const TOP_BAR: f32 = TOP_BAND;
/// The gap between the top bar's lower rule and the first thing on the page. Part of the
/// page, so it scrolls away with it: what scrolls under the bar goes under at the rule itself,
/// with no strip of the painting between (owner, 2026-12-01).
pub const BELOW_TOP_BAR: f32 = 10.0;
/// The tile's radius, centre to point: half the band, so it fits it exactly.
const TILE_RADIUS: f32 = TOP_BAND / 2.0;

// ── The game's art ───────────────────────────────────────────────────────────

/// The game's pictures, uploaded as textures, which the painting below reaches for.
#[derive(Clone)]
struct Art {
    backdrop: Option<egui::TextureHandle>,
    fans: Option<[egui::TextureHandle; 2]>,
    /// The ring and the glass a card's emblem is drawn with, only ever together.
    emblem: Option<[egui::TextureHandle; 2]>,
    /// The Mods menu's round check, its eight states (`ROUND_CHECK_ROWS`).
    check: Option<[egui::TextureHandle; 8]>,
    /// This release's wonder, a square: the main button's face shows the circle in it.
    wonder: Option<egui::TextureHandle>,
    /// The Freedom ideology's torch, the CivFanatics link's mark: its pixels, from which it is
    /// drawn at each size it is shown ([`LinkMark::sized`]).
    torch: Option<Arc<egui::ColorImage>>,
}

fn art_id() -> egui::Id {
    egui::Id::new("civ5vp-game-art")
}

/// Hand the skin the game's pictures. Kept on the context, so every painter below finds them
/// without each screen having to pass them down.
pub fn install_art(ctx: &egui::Context, art: crate::game_art::GameArt) {
    let backdrop = art
        .backdrop
        .map(|picture| ctx.load_texture("backdrop", picture, egui::TextureOptions::LINEAR));
    // Drawn at a quarter of their size and less: without mipmaps a fan sparkles.
    let small = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    let fans = art.fans.map(|[left, right]| {
        [
            ctx.load_texture("fan-left", left, small),
            ctx.load_texture("fan-right", right, small),
        ]
    });
    let emblem = art.icon_frame.zip(art.bare_disc).map(|(ring, glass)| {
        [
            ctx.load_texture("icon-frame", ring, small),
            ctx.load_texture("bare-disc", glass, small),
        ]
    });
    let check = art.round_check.map(|states| {
        let mut k = 0;
        states.map(|state| {
            k += 1;
            ctx.load_texture(format!("round-check-{k}"), state, small)
        })
    });
    // Drawn at a quarter of its size.
    let wonder = art
        .wonder
        .map(|picture| ctx.load_texture("wonder", picture, small));
    let torch = art.torch.map(Arc::new);
    ctx.data_mut(|data| {
        data.insert_temp(
            art_id(),
            Art {
                backdrop,
                fans,
                emblem,
                check,
                wonder,
                torch,
            },
        );
    });
}

/// Go without the game's pictures: the game folder is gone or was never found.
pub fn remove_art(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<Art>(art_id()));
}

fn art(ctx: &egui::Context) -> Option<Art> {
    ctx.data(|data| data.get_temp::<Art>(art_id()))
}

/// The window's ground: page navy, and over it the game's main-menu painting, covering the
/// window as the Civilopedia's backdrop does - scaled to fill it, centred, cropped at the
/// edges, and fixed to the window while the page scrolls over it.
pub fn backdrop(ui: &egui::Ui) {
    let window = ui.ctx().content_rect();
    let painter = ui.ctx().layer_painter(egui::LayerId::background());
    painter.rect_filled(window, 0.0, theme::PAGE_NAVY);
    let Some(texture) = art(ui.ctx()).and_then(|art| art.backdrop) else {
        return;
    };
    let size = texture.size_vec2();
    let scale = (window.width() / size.x).max(window.height() / size.y);
    painter.image(
        texture.id(),
        Rect::from_center_size(window.center(), size * scale),
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// A note laid straight on the page, set on a small plate of see-through black so it reads over
/// any part of the painting: Parchment bright, the plate shrink-wrapped to the text with a
/// little air, its corners rounded as every box is.
pub fn page_note(ui: &mut egui::Ui, text: egui::RichText) -> egui::Response {
    on_plate(ui, text.color(theme::PARCHMENT_BRIGHT).into())
}

/// Text on its plate: the one way anything is laid straight on the painting. The plate is
/// uniform - the same see-through black under every line, never a haze fading out - so the
/// page reads as boxes over a picture, as the panels do. Wraps as a label does.
fn on_plate(ui: &mut egui::Ui, text: egui::WidgetText) -> egui::Response {
    let spoken = text.text().to_owned();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        ui.available_width() - 2.0 * NOTE_PADDING.x,
        egui::TextStyle::Body,
    );
    let (rect, response) =
        ui.allocate_exact_size(galley.size() + 2.0 * NOTE_PADDING, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &spoken));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, NOTE_RADIUS, plate_fill());
        painter.galley(rect.min + NOTE_PADDING, galley, ui.visuals().text_color());
    }
    response
}

/// The plate's see-through black.
fn plate_fill() -> Color32 {
    Color32::from_black_alpha(NOTE_PLATE_ALPHA)
}

/// A plate's corners, rounded as every box is.
const NOTE_RADIUS: f32 = 4.0;

/// Several widgets in a row on one plate, as a note sits on its own: the installing line and
/// its clock. Each stays its own label, for a screen reader as for the eye.
pub fn plate_row<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(plate_fill())
        .corner_radius(NOTE_RADIUS)
        .inner_margin(egui::Margin::symmetric(
            NOTE_PADDING.x as i8,
            NOTE_PADDING.y as i8,
        ))
        .show(ui, |ui| ui.horizontal(contents).inner)
        .inner
}

/// A whole-width plate under several lines: what the Details under the bar open to.
pub fn plate_block<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(plate_fill())
        .corner_radius(NOTE_RADIUS)
        .inner_margin(egui::Margin::symmetric(
            NOTE_PADDING.x as i8,
            NOTE_PADDING.y as i8,
        ))
        .show(ui, contents)
        .inner
}

/// A small word on a plate with a fold's marker before it - pointing right while folded, down
/// while open - that opens what is kept under it: the Details under the bar (owner,
/// 2026-12-01). Brightens under the pointer, as everything clickable does.
pub fn detail_toggle(ui: &mut egui::Ui, caption: &str, open: bool) -> egui::Response {
    let galley = egui::WidgetText::from(egui::RichText::new(caption).small()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let marker = galley.size().y;
    let size = vec2(marker + galley.size().x, galley.size().y) + 2.0 * NOTE_PADDING;
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, caption)
    });
    ray_block(ui, RayBlock::rect(rect));
    if ui.is_rect_visible(rect) {
        let ink = if response.hovered() {
            theme::GOLD_BRIGHT
        } else {
            theme::PARCHMENT_DIM
        };
        let painter = ui.painter();
        painter.rect_filled(rect, NOTE_RADIUS, plate_fill());
        let middle = pos2(rect.left() + NOTE_PADDING.x + 0.35 * marker, rect.center().y);
        let r = 0.26 * marker;
        let points = if open {
            vec![
                middle + vec2(-r, -0.6 * r),
                middle + vec2(r, -0.6 * r),
                middle + vec2(0.0, 0.9 * r),
            ]
        } else {
            vec![
                middle + vec2(-0.6 * r, -r),
                middle + vec2(0.9 * r, 0.0),
                middle + vec2(-0.6 * r, r),
            ]
        };
        painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
        painter.galley_with_override_text_color(
            rect.min + vec2(NOTE_PADDING.x + marker, NOTE_PADDING.y),
            galley,
            ink,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The plate under something on the page that is more than a line of text - the Storage
/// section, its heading and what it opens to. Shrinks to its contents as a note's plate does.
pub fn plate_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(plate_fill())
        .corner_radius(NOTE_RADIUS)
        // Less air than a note's: the Storage heading is a button and brings its own.
        .inner_margin(egui::Margin {
            left: 6,
            right: 2,
            top: 0,
            bottom: 0,
        })
}

/// The air between a page note and the edge of its plate.
const NOTE_PADDING: egui::Vec2 = vec2(8.0, 3.0);
/// How much of the painting a page note's plate hides.
const NOTE_PLATE_ALPHA: u8 = 150;

/// The page under the top bar: no fill of its own, as the backdrop is the ground.
///
/// No margin on either side: both are held *inside* the scrolling area instead, as its content
/// margin. egui hands a wheel event to a scroll area only while the pointer is within that
/// area's own rectangle, so a side margin left out here is a strip of the window where the wheel
/// does nothing - which is how the left edge behaved until 0.1.5. None at the top either: the
/// top bar runs to the window's top edge.
pub fn page(style: &egui::Style) -> egui::Frame {
    egui::Frame::central_panel(style)
        .fill(Color32::TRANSPARENT)
        .inner_margin(egui::Margin {
            bottom: PAGE_MARGIN,
            ..egui::Margin::ZERO
        })
}

// ── The rim ──────────────────────────────────────────────────────────────────

/// A rim's three tones, top to bottom. It holds its top tone along the top, passes into the
/// side tone over [`RIM_PASS`] down the sides, and into the bottom tone along the bottom: lit
/// from straight above, as the game lights its frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tones {
    pub top: Color32,
    pub side: Color32,
    pub bottom: Color32,
}

impl Tones {
    /// A panel's rim, and a widget's at rest.
    pub const PANEL: Self = Self {
        top: theme::RIM_TOP,
        side: theme::RIM_SIDE,
        bottom: theme::RIM_BOTTOM,
    };
    /// The quieter rim: dimmer and lower in contrast, for the small marks - checkboxes, radio
    /// buttons - and for anything that cannot be used.
    pub const QUIET: Self = Self {
        top: theme::QUIET_TOP,
        side: theme::QUIET_SIDE,
        bottom: theme::QUIET_BOTTOM,
    };
    /// Hovered, pressed or open: the top tone brightens.
    pub const LIT: Self = Self {
        top: theme::LIT_TOP,
        ..Self::PANEL
    };
    /// Keyboard focus: a brighter rim, in the box's own shape, instead of an outline.
    pub const FOCUS: Self = Self {
        top: theme::FOCUS_TOP,
        side: theme::FOCUS_SIDE,
        bottom: theme::RIM_BOTTOM,
    };

    /// A rim in an outcome's colour, for a notice: its accent down the sides, a little
    /// brighter along the top, deeper along the bottom.
    fn accent(accent: Color32) -> Self {
        Self {
            top: lerp(accent, theme::PARCHMENT_BRIGHT, 0.25),
            side: accent,
            bottom: lerp(accent, Color32::BLACK, 0.45),
        }
    }

    /// The tone at height `y` of a rim running from `top` to `bottom`.
    fn at(self, y: f32, top: f32, bottom: f32) -> Color32 {
        let pass = RIM_PASS.min((bottom - top) / 2.0).max(f32::EPSILON);
        if y - top < pass {
            lerp(self.top, self.side, ((y - top) / pass).clamp(0.0, 1.0))
        } else if bottom - y < pass {
            lerp(
                self.bottom,
                self.side,
                ((bottom - y) / pass).clamp(0.0, 1.0),
            )
        } else {
            self.side
        }
    }
}

/// A box's state, as its rim and fill answer it.
fn tones_for(response: &egui::Response) -> Tones {
    if !response.enabled() {
        Tones::QUIET
    } else if response.has_focus() && !response.hovered() {
        Tones::FOCUS
    } else if response.hovered() || response.is_pointer_button_down_on() || response.has_focus() {
        Tones::LIT
    } else {
        Tones::PANEL
    }
}

fn lerp(from: Color32, to: Color32, t: f32) -> Color32 {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(from.r(), to.r()),
        mix(from.g(), to.g()),
        mix(from.b(), to.b()),
        mix(from.a(), to.a()),
    )
}

/// The outline of a rectangle with its corners rounded to `radius`, clockwise from the top
/// of its left side, as a polygon fine enough that no facet shows at `pixels_per_point`.
fn rounded(rect: Rect, radius: f32, pixels_per_point: f32) -> Vec<Pos2> {
    rounded_each(rect, [radius; 4], pixels_per_point)
}

/// [`rounded`], each corner to its own radius: top left, top right, bottom right, bottom left.
fn rounded_each(rect: Rect, radii: [f32; 4], pixels_per_point: f32) -> Vec<Pos2> {
    let most = (rect.width() / 2.0).min(rect.height() / 2.0);
    let radii = radii.map(|radius| radius.clamp(0.0, most));
    let corners = [
        (rect.left_top(), vec2(1.0, 1.0), 180.0_f32),
        (rect.right_top(), vec2(-1.0, 1.0), 270.0),
        (rect.right_bottom(), vec2(-1.0, -1.0), 0.0),
        (rect.left_bottom(), vec2(1.0, -1.0), 90.0),
    ];
    let mut points: Vec<Pos2> = Vec::new();
    for ((corner, inward, start), radius) in corners.into_iter().zip(radii) {
        if radius <= 0.0 {
            points.push(corner);
            continue;
        }
        let centre = corner + inward * radius;
        let steps = ((radius * pixels_per_point).ceil() as usize).clamp(3, 24);
        for step in 0..=steps {
            let angle = (start + 90.0 * step as f32 / steps as f32).to_radians();
            let point = centre + radius * vec2(angle.cos(), angle.sin());
            if points.last().is_none_or(|last| last.distance(point) > 1e-3) {
                points.push(point);
            }
        }
    }
    if points.len() > 1 && points[0].distance(points[points.len() - 1]) <= 1e-3 {
        points.pop();
    }
    points
}

/// The six corners of a pointy-top hexagon - the game's map tile - with `radius` from the
/// centre to its top and bottom points.
fn hexagon(centre: Pos2, radius: f32) -> Vec<Pos2> {
    let side = radius * HEX_WIDTH_RATIO;
    vec![
        pos2(centre.x, centre.y - radius),
        pos2(centre.x + side, centre.y - radius / 2.0),
        pos2(centre.x + side, centre.y + radius / 2.0),
        pos2(centre.x, centre.y + radius),
        pos2(centre.x - side, centre.y + radius / 2.0),
        pos2(centre.x - side, centre.y - radius / 2.0),
    ]
}

/// Width of a pointy-top hexagon over its height: √3 / 2.
const HEX_WIDTH_RATIO: f32 = 0.866_025_4;

/// A closed outline with a vertex added wherever it crosses `y`, so a colour pinned to the
/// vertices changes there and not somewhere between two far-apart corners.
fn split_at(outline: &[Pos2], y: f32) -> Vec<Pos2> {
    let mut split = Vec::with_capacity(outline.len() + 2);
    for (i, &a) in outline.iter().enumerate() {
        split.push(a);
        let b = outline[(i + 1) % outline.len()];
        if (a.y - y) * (b.y - y) < 0.0 {
            let t = (y - a.y) / (b.y - a.y);
            split.push(a + (b - a) * t);
        }
    }
    split
}

/// Every stretch of a closed path with the unit normal pointing away from `inside`.
fn normals(points: &[Pos2], inside: Pos2) -> Vec<egui::Vec2> {
    (0..points.len())
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            let direction = (b - a).normalized();
            let normal = vec2(direction.y, -direction.x);
            if normal.dot(a - inside) < 0.0 {
                -normal
            } else {
                normal
            }
        })
        .collect()
}

/// A closed path with every stretch moved `distance` towards `inside`, each corner where its
/// two moved stretches meet - so the new path runs parallel to the old at the same distance
/// everywhere. A negative distance moves it out.
fn offset_path(points: &[Pos2], inside: Pos2, distance: f32) -> Vec<Pos2> {
    let count = points.len();
    let moved: Vec<(Pos2, egui::Vec2)> = normals(points, inside)
        .into_iter()
        .enumerate()
        .map(|(i, normal)| {
            let (a, b) = (points[i], points[(i + 1) % count]);
            (a - normal * distance, (b - a).normalized())
        })
        .collect();
    (0..count)
        .map(|i| {
            let ((p, d), (q, e)) = (moved[(i + count - 1) % count], moved[i]);
            let cross = d.x * e.y - d.y * e.x;
            if cross.abs() < 1e-6 {
                return q;
            }
            let t = ((q.x - p.x) * e.y - (q.y - p.y) * e.x) / cross;
            p + d * t
        })
        .collect()
}

/// The centre of a polygon's corners: inside any convex one.
fn centroid(points: &[Pos2]) -> Pos2 {
    let sum = points
        .iter()
        .fold(egui::Vec2::ZERO, |sum, point| sum + point.to_vec2());
    (sum / points.len().max(1) as f32).to_pos2()
}

/// The rim: a 2 px band just inside `outline`, each point of it in the tone [`Tones::at`] gives
/// its height. Built as a mesh with a one-pixel feather either side, so its edges are as soft
/// as egui's own anti-aliasing and no softer.
fn rim(outline: &[Pos2], tones: Tones, pixel: f32) -> Shape {
    let (top, bottom) = outline
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    let pass = RIM_PASS.min((bottom - top) / 2.0);
    let outline = split_at(&split_at(outline, top + pass), bottom - pass);
    let inside = centroid(&outline);

    let soft = pixel / 2.0;
    let depths = [-soft, soft, RIM - soft, RIM + soft];
    let opaque = [false, true, true, false];
    let rows: Vec<Vec<Pos2>> = depths
        .iter()
        .map(|depth| offset_path(&outline, inside, *depth))
        .collect();

    let mut mesh = egui::Mesh::default();
    let count = outline.len() as u32;
    for (row, solid) in rows.iter().zip(opaque) {
        for point in row {
            let colour = if solid {
                tones.at(point.y, top, bottom)
            } else {
                Color32::TRANSPARENT
            };
            mesh.colored_vertex(*point, colour);
        }
    }
    for band in 0..rows.len() as u32 - 1 {
        for i in 0..count {
            let next = (i + 1) % count;
            let (a, b) = (band * count + i, band * count + next);
            let (c, d) = (a + count, b + count);
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Shape::mesh(mesh)
}

/// A filled shape inside its rim: the fill runs to the rim's inner edge and no further, so a
/// see-through fill never darkens the rim's tones.
fn filled(outline: &[Pos2], fill: Color32) -> Shape {
    Shape::convex_polygon(
        offset_path(outline, centroid(outline), RIM - 0.5),
        fill,
        Stroke::NONE,
    )
}

/// One physical pixel, in points.
fn pixel_of(ui: &egui::Ui) -> f32 {
    1.0 / ui.ctx().pixels_per_point()
}

/// A raised box - a button - as [`rimmed_box`], with the game's shading over its fill, as the
/// Civilopedia's buttons and drop-downs wear it (2026-11-26): panels, wells and fields stay flat.
fn shaded_box(ui: &egui::Ui, rect: Rect, radius: f32, fill: Color32, tones: Tones) -> Shape {
    let ppp = ui.ctx().pixels_per_point();
    let rect = rect.round_to_pixels(ppp);
    let outline = rounded(rect, radius, ppp);
    Shape::Vec(vec![
        shaded_fill(rect, [radius; 4], fill, true, ppp),
        rim(&outline, tones, pixel_of(ui)),
    ])
}

/// A box: `fill` inside a rim of `tones`, corners rounded to `radius`.
fn rimmed_box(ui: &egui::Ui, rect: Rect, radius: f32, fill: Color32, tones: Tones) -> Shape {
    let rect = rect.round_to_pixels(ui.ctx().pixels_per_point());
    let outline = rounded(rect, radius, ui.ctx().pixels_per_point());
    Shape::Vec(vec![
        filled(&outline, fill),
        rim(&outline, tones, pixel_of(ui)),
    ])
}

// ── The centre line ──────────────────────────────────────────────────────────

/// How wide a centred note grows before it wraps: a comfortable line, not the panel's width.
const NOTE_WIDTH: f32 = 660.0;

/// A row of things on the panel's centre line, as the main button is (2026-11-30): the card's choices
/// stand on one axis, under the wordmark. The row's width is known only once it is laid out, so
/// it is remembered from the frame before, and a frame that finds it changed is drawn again.
pub fn centered_row<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let id = ui.id().with(("centered-row", id_salt));
    let known: Option<f32> = ui.ctx().data(|data| data.get_temp(id));
    let ppp = ui.ctx().pixels_per_point();
    let indent = known.map_or(0.0, |width| ((ui.available_width() - width) / 2.0).max(0.0));
    let indent = (indent * ppp).round() / ppp;
    let (inner, width) = ui
        .horizontal(|ui| {
            // Never laid out before: measured this frame without being drawn, so it is not
            // seen jumping to the centre.
            if known.is_none() {
                ui.set_invisible();
            }
            ui.add_space(indent);
            let start = ui.cursor().left();
            let inner = contents(ui);
            (inner, ui.min_rect().right() - start)
        })
        .inner;
    if known.is_none_or(|known| (known - width).abs() > 0.5) {
        ui.ctx().data_mut(|data| data.insert_temp(id, width));
        ui.ctx().request_repaint();
    }
    inner
}

/// A short explanation on the centre line: its lines centred, wrapping at a comfortable width.
pub fn centered_note(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    let width = ui.available_width().min(NOTE_WIDTH);
    let side = ((ui.available_width() - width) / 2.0).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(side);
        ui.allocate_ui_with_layout(
            vec2(width, 0.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                // Laid out here rather than by `ui.label`, for the box of each of its lines:
                // the rays stop at the lines, not at the box round them all.
                let (at, galley, response) = egui::Label::new(text).layout_in_ui(ui);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), galley.text())
                });
                for row in &galley.rows {
                    ray_block(ui, RayBlock::text(row.rect().translate(at.to_vec2())));
                }
                if ui.is_rect_visible(response.rect) {
                    ui.painter().galley(at, galley, ui.visuals().text_color());
                }
                response
            },
        )
        .inner
    })
    .inner
}

// ── Tooltips ─────────────────────────────────────────────────────────────────

/// How wide a tooltip grows before its text wraps.
const TIP_WIDTH: f32 = 380.0;
/// The game's tooltip, and the Civilopedia's: black, letting a tenth of the page through.
const TIP_FILL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 230);
/// Between the thing explained and its tooltip.
const TIP_GAP: f32 = 4.0;

/// A tooltip, as the Civilopedia's previews and the game's own: black and see-through inside
/// the panels' rim, the text in bright parchment, just under the thing it explains.
///
/// Shown while the pointer is over it, at once and whether or not it can be used - as the
/// Civilopedia's appear, on hover. egui's own wait for the pointer to rest half a second, show
/// nothing after a click until the pointer moves, and nothing on a greyed-out control unless
/// it is given a second text, so a player who moved, clicked or met a disabled button never
/// saw why.
pub trait Tip: Sized {
    /// Explain this under the pointer, enabled or not.
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self;
    /// Explain this only while it cannot be used: why not.
    fn tip_when_disabled(self, text: impl Into<egui::WidgetText>) -> Self;
    /// [`Tip::tip`] for a text that takes working out: made only while it is shown.
    fn tip_with<W: Into<egui::WidgetText>>(self, text: impl FnOnce() -> W) -> Self;
}

impl Tip for egui::Response {
    fn tip(self, text: impl Into<egui::WidgetText>) -> Self {
        if tip_shown(&self) {
            show_tip(&self, text.into());
        }
        self
    }

    fn tip_when_disabled(self, text: impl Into<egui::WidgetText>) -> Self {
        if self.enabled() {
            return self;
        }
        self.tip(text)
    }

    fn tip_with<W: Into<egui::WidgetText>>(self, text: impl FnOnce() -> W) -> Self {
        if tip_shown(&self) {
            show_tip(&self, text().into());
        }
        self
    }
}

/// Under the pointer - its own layer's, so a dropdown or window over it hides it - and no
/// button held, so a press or a drag is not covered by its own explanation.
fn tip_shown(response: &egui::Response) -> bool {
    let ctx = &response.ctx;
    ctx.rect_contains_pointer(response.layer_id, response.interact_rect)
        && !ctx.input(|input| input.pointer.any_down())
}

fn show_tip(response: &egui::Response, text: egui::WidgetText) {
    show_tip_under(response, None, text);
}

/// [`show_tip`], or with `under` as wide as a rect and hung under it rather than under the
/// widget: a list's tip that leaves the list's other lines in sight.
fn show_tip_under(response: &egui::Response, under: Option<Rect>, text: egui::WidgetText) {
    let width = under.map_or(TIP_WIDTH, |rect| rect.width());
    let mut tooltip = egui::Tooltip::for_widget(response);
    tooltip.popup = tooltip
        .popup
        .frame(egui::Frame::NONE)
        .gap(TIP_GAP)
        .width(width);
    if let Some(rect) = under {
        tooltip.popup = tooltip
            .popup
            .anchor(egui::PopupAnchor::ParentRect(rect))
            .align(egui::RectAlign::BOTTOM_START)
            .align_alternatives(&[egui::RectAlign::TOP_START]);
    }
    tooltip.show(|ui| {
        let ground = ui.painter().add(Shape::Noop);
        let inner = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(9, 6))
            .show(ui, |ui| {
                // Under a rect, the words keep inside it: its width less the margins.
                ui.set_max_width(under.map_or(TIP_WIDTH, |_| width - 18.0));
                ui.add(
                    egui::Label::new(text.color(theme::PARCHMENT_BRIGHT))
                        .wrap_mode(egui::TextWrapMode::Wrap),
                );
            });
        let rect = inner.response.rect;
        let shadow = ui.visuals().popup_shadow.as_shape(rect, RADIUS);
        ui.painter().set(
            ground,
            Shape::Vec(vec![
                shadow.into(),
                rimmed_box(ui, rect, RADIUS, TIP_FILL, Tones::PANEL),
            ]),
        );
    });
}

// ── Text on the page ─────────────────────────────────────────────────────────

/// A label laid straight on the page rather than in a panel: on its plate, in its own colour.
pub fn page_label(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    on_plate(ui, text.into())
}

// ── Panels ───────────────────────────────────────────────────────────────────

/// A framed panel: see-through navy over the page, the panel rim around it, a fan in each top
/// corner, and an optional section heading. Spans the full content width.
pub fn panel<R>(
    ui: &mut egui::Ui,
    caption: Option<&str>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    framed(
        ui,
        theme::panel_glass(),
        Tones::PANEL,
        true,
        caption,
        contents,
    )
}

/// A group inside a panel: a quiet rim round a ground a shade above the panel's, for one thing
/// the panel holds apart from the rest - Vox Populi, first among the card's mods. No fans and
/// no caption: it is not a section.
pub fn group<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let ground = Color32::from_rgba_unmultiplied(
        theme::RAISED_NAVY.r(),
        theme::RAISED_NAVY.g(),
        theme::RAISED_NAVY.b(),
        150,
    );
    framed(ui, ground, Tones::QUIET, false, None, contents)
}

/// The notice variant of the panel: the rim takes an outcome accent and the ground warms very
/// slightly toward it; the text stays parchment - the rim carries the tone. No fans: a notice
/// is a message within a section, not a section.
pub fn notice<R>(
    ui: &mut egui::Ui,
    accent: Color32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let glass = theme::panel_glass();
    let warmed = Color32::from_rgba_unmultiplied(
        theme::PANEL_NAVY.r().saturating_add(accent.r() / 24),
        theme::PANEL_NAVY.g().saturating_add(accent.g() / 24),
        theme::PANEL_NAVY.b().saturating_add(accent.b() / 24),
        glass.a(),
    );
    framed(ui, warmed, Tones::accent(accent), false, None, contents)
}

fn framed<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    tones: Tones,
    fans: bool,
    caption: Option<&str>,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    // The ground has to be painted before the content but sized after it, so a placeholder
    // shape is reserved now and replaced once the frame knows its rectangle.
    let ground = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::same(PANEL_PADDING))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(caption) = caption {
                section_heading(ui, caption);
            }
            contents(ui)
        });

    let ppp = ui.ctx().pixels_per_point();
    let rect = inner.response.rect.round_to_pixels(ppp);
    let outline = rounded(rect, RADIUS, ppp);
    let mut shapes = vec![filled(&outline, fill)];
    // The rays of the card lie on its ground, and the fans lie on the rays (owner,
    // 2026-12-01): with rays painted on this panel, its fans go in the place kept over them.
    let over_rays = ui
        .ctx()
        .data_mut(|data| {
            let over = data.get_temp::<OverRays>(over_rays_id());
            data.remove::<OverRays>(over_rays_id());
            over
        })
        .filter(|over| over.layer == ui.layer_id());
    if fans && let Some([left, right]) = art(ui.ctx()).and_then(|art| art.fans) {
        let pair = [
            fan(rect, left.id(), false, ppp),
            fan(rect, right.id(), true, ppp),
        ];
        match over_rays {
            Some(over) => ui.painter().set(over.slot, Shape::Vec(pair.into())),
            None => shapes.extend(pair),
        }
    }
    shapes.push(rim(&outline, tones, pixel_of(ui)));
    ui.painter().set(ground, Shape::Vec(shapes));
    inner.inner
}

/// The place kept over the rays painted on a panel this frame, for what of the panel's own
/// art lies on them: its corner fans.
#[derive(Clone, Copy)]
struct OverRays {
    layer: egui::LayerId,
    slot: egui::layers::ShapeIdx,
}

fn over_rays_id() -> egui::Id {
    egui::Id::new("civ5vp-over-the-rays")
}

/// One corner fan, the game's Wonder popup corner: [`FAN`] square from the rim's outer
/// corner, cut to the panel's rounded inner box, so the rim lies over its outer edge and it
/// begins right where the rim ends.
fn fan(panel: Rect, texture: egui::TextureId, right: bool, ppp: f32) -> Shape {
    let square = if right {
        Rect::from_min_size(
            pos2(panel.right() - FAN, panel.top()),
            egui::Vec2::splat(FAN),
        )
    } else {
        Rect::from_min_size(panel.left_top(), egui::Vec2::splat(FAN))
    };
    // The square cut to the inner box: its rounded corner, then the rest of the square.
    let inner = panel.shrink(RIM);
    let radius = RADIUS - RIM;
    let steps = ((radius * ppp).ceil() as usize).clamp(3, 24);
    let (centre, from) = if right {
        (
            pos2(inner.right() - radius, inner.top() + radius),
            270.0_f32,
        )
    } else {
        (pos2(inner.left() + radius, inner.top() + radius), 180.0)
    };
    let mut points: Vec<Pos2> = (0..=steps)
        .map(|step| {
            let angle = (from + 90.0 * step as f32 / steps as f32).to_radians();
            centre + radius * vec2(angle.cos(), angle.sin())
        })
        .collect();
    if right {
        points.extend([
            pos2(inner.right(), square.bottom()),
            square.left_bottom(),
            pos2(square.left(), inner.top()),
        ]);
    } else {
        points.extend([
            pos2(square.right(), inner.top()),
            square.right_bottom(),
            pos2(inner.left(), square.bottom()),
        ]);
    }
    let mut mesh = egui::Mesh::with_texture(texture);
    for point in &points {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: *point,
            uv: ((*point - square.min) / FAN).to_pos2(),
            color: Color32::WHITE,
        });
    }
    for i in 1..points.len() as u32 - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    Shape::mesh(mesh)
}

/// A section's heading: its name in warm gold over a dark drop a pixel down, with no glow, and a
/// rule running on from it to the panel's edge, standing on the name's baseline.
fn section_heading(ui: &mut egui::Ui, caption: &str) {
    heading_row(ui, caption, None);
}

/// A panel that folds: closed, only its heading, a ▸ before the name; open, ▾ and what it holds,
/// as the Civilopedia's folding sections (its home page's categories). The whole heading row
/// opens and closes it, and brightens under the pointer, as everything clickable there does.
pub fn fold<R>(
    ui: &mut egui::Ui,
    caption: &str,
    open: &mut bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    framed(ui, theme::panel_glass(), Tones::PANEL, true, None, |ui| {
        if heading_row(ui, caption, Some(*open)).clicked() {
            *open = !*open;
            // What follows the heading changes height: lay the page out again now.
            ui.ctx().request_discard("a section folded or unfolded");
        }
        // The body glides open and shut, drawn while it closes (motion.rs).
        crate::motion::reveal(ui, caption, *open, |ui| {
            ui.add_space(4.0);
            contents(ui)
        })
    })
}

/// The heading row: [`section_heading`]'s, and with `fold` a marker before the name - pointing
/// right while folded, down while open - the row a button that says which.
fn heading_row(ui: &mut egui::Ui, caption: &str, fold: Option<bool>) -> egui::Response {
    let galley = egui::WidgetText::from(
        egui::RichText::new(caption)
            .size(theme::CAPTION_SIZE)
            .color(theme::HEADING),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let width = ui.available_width();
    let sense = if fold.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), sense);
    response.widget_info(|| match fold {
        Some(open) => {
            egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, caption)
        }
        None => egui::WidgetInfo::labeled(egui::WidgetType::Label, true, caption),
    });
    ui.add_space(2.0);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    // Brightened under the pointer: a quarter more light, as the Civilopedia's clickables.
    let lit = |colour: Color32| {
        if fold.is_some() && response.hovered() {
            let up = |c: u8| (f32::from(c) * 1.25).min(255.0) as u8;
            Color32::from_rgb(up(colour.r()), up(colour.g()), up(colour.b()))
        } else {
            colour
        }
    };
    let marker = if fold.is_some() {
        0.8 * theme::CAPTION_SIZE
    } else {
        0.0
    };
    if let Some(open) = fold {
        let middle = pos2(
            rect.left() + 0.3 * theme::CAPTION_SIZE,
            rect.center().y + 1.0,
        );
        fold_marker(painter, middle, 0.24 * theme::CAPTION_SIZE, open, lit(theme::HEADING));
    }
    let text_at = rect.min + vec2(marker, 0.0);
    // The Civilopedia's title glow, and its black drop, under the name.
    heading_glow(ui, &galley, text_at);
    painter.galley_with_override_text_color(text_at, galley.clone(), lit(theme::HEADING));

    // The rule: a rim's top tone over its side tone, raised off the baseline by about the
    // height of a lowercase letter's middle.
    let ppp = ui.ctx().pixels_per_point();
    let baseline = galley
        .rows
        .first()
        .and_then(|row| row.row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(galley.size().y * 0.8);
    let y = (rect.top() + baseline - 0.3 * theme::CAPTION_SIZE).round_to_pixels(ppp);
    let from = rect.left() + marker + galley.size().x + 0.6 * theme::CAPTION_SIZE;
    if from < rect.right() {
        rule(painter, from..=rect.right(), y, 1.0, pixel_of(ui));
    }
    response
}

/// The ▸ of a fold, turned a quarter down when open: a triangle of radius `r` in `ink`, centred
/// on `middle`, over its black drop.
fn fold_marker(painter: &egui::Painter, middle: Pos2, r: f32, open: bool, ink: Color32) {
    let points = if open {
        vec![
            middle + vec2(-r, -0.6 * r),
            middle + vec2(r, -0.6 * r),
            middle + vec2(0.0, 0.9 * r),
        ]
    } else {
        vec![
            middle + vec2(-0.6 * r, -r),
            middle + vec2(0.9 * r, 0.0),
            middle + vec2(-0.6 * r, r),
        ]
    };
    painter.add(Shape::convex_polygon(
        points.iter().map(|p| *p + vec2(0.0, 1.0)).collect(),
        Color32::from_black_alpha(160),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// A fold inside a section: a heading of a kind of thing - its ▸, its name in Gold bright, how
/// many there are - that folds what is under it away, the row a button that says which. Lighter
/// than [`fold`]: no frame of its own, and no rule.
pub fn sub_fold<R>(
    ui: &mut egui::Ui,
    caption: &str,
    count: usize,
    open: &mut bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let size = ui.text_style_height(&egui::TextStyle::Body);
    let marker = 0.9 * size;
    let name = egui::WidgetText::from(egui::RichText::new(caption).color(theme::GOLD_BRIGHT))
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let counted = egui::WidgetText::from(
        egui::RichText::new(format!("{count}")).small().color(theme::PARCHMENT_DIM),
    )
    .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Small);
    let gap = 0.5 * size;
    let width = marker + name.size().x + gap + counted.size().x;
    let (rect, response) = ui.allocate_exact_size(vec2(width, name.size().y), egui::Sense::click());
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .blocks_rays(ui);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, *open, caption)
    });
    if response.clicked() {
        *open = !*open;
        ui.ctx().request_discard("a kind folded or unfolded");
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let lit = |colour: Color32| {
            if response.hovered() {
                let up = |c: u8| (f32::from(c) * 1.25).min(255.0) as u8;
                Color32::from_rgb(up(colour.r()), up(colour.g()), up(colour.b()))
            } else {
                colour
            }
        };
        let middle = pos2(rect.left() + 0.35 * size, rect.center().y);
        fold_marker(painter, middle, 0.22 * size, *open, lit(theme::GOLD_BRIGHT));
        let at = rect.min + vec2(marker, 0.0);
        painter.galley_with_override_text_color(at, name.clone(), lit(theme::GOLD_BRIGHT));
        let below = name.size().y - counted.size().y;
        painter.galley(
            at + vec2(name.size().x + gap, 0.75 * below),
            counted,
            theme::PARCHMENT_DIM,
        );
    }
    // What is under it starts where its name does, under the name and not the ▸.
    crate::motion::reveal(ui, &format!("sub-fold {caption}"), *open, |ui| {
        ui.horizontal_top(|ui| {
            ui.add_space(marker - ui.spacing().item_spacing.x);
            ui.vertical(contents).inner
        })
        .inner
    })
}

// ── The title glow ───────────────────────────────────────────────────────────

/// The Civilopedia's title glow (`civ5.css`, its section headings), as CSS text-shadows, top
/// first: each a blur radius in points - twice the Gaussian's sigma, as a browser reads one -
/// a drop down, the colour and its opacity.
const TITLE_SHADOWS: [(f32, f32, Color32, f32); 3] = [
    (6.0, 0.0, Color32::from_rgb(0xE7, 0xB4, 0x50), 0.75),
    (14.0, 0.0, Color32::from_rgb(0xE7, 0xAA, 0x3C), 0.35),
    (2.0, 1.0, Color32::BLACK, 1.0),
];

/// Paint the title glow for `galley`, set at `at`: its glyphs, copied out of egui's font atlas
/// at the screen's density, blurred as a browser blurs a text-shadow, each shadow tinted and laid
/// under the one before. Made once per heading and density, then kept as a texture.
fn heading_glow(ui: &egui::Ui, galley: &Arc<egui::Galley>, at: Pos2) {
    let ppp = ui.ctx().pixels_per_point();
    let reach = TITLE_SHADOWS
        .iter()
        .map(|(blur, drop, ..)| 1.5 * blur + drop)
        .fold(0.0, f32::max);
    let margin = (reach * ppp).ceil() as usize;
    let key = egui::Id::new((
        "title-glow",
        galley.text(),
        galley.size().x.to_bits(),
        galley.size().y.to_bits(),
        ppp.to_bits(),
    ));
    let texture = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(key));
    let texture = texture.unwrap_or_else(|| {
        let image = glow_image(ui.ctx(), galley, ppp, margin);
        let texture = ui
            .ctx()
            .load_texture("title-glow", image, egui::TextureOptions::LINEAR);
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, texture.clone()));
        texture
    });
    let size = texture.size_vec2() / ppp;
    let offset = margin as f32 / ppp;
    let rect = Rect::from_min_size(at - vec2(offset, offset), size).round_to_pixels(ppp);
    ui.painter().image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// The glow's picture: the glyphs' coverage, `margin` pixels of room round it, each of
/// [`TITLE_SHADOWS`] blurred from it and laid under the one before, premultiplied.
fn glow_image(
    ctx: &egui::Context,
    galley: &egui::Galley,
    ppp: f32,
    margin: usize,
) -> egui::ColorImage {
    let width = (galley.size().x * ppp).ceil() as usize + 2 * margin;
    let height = (galley.size().y * ppp).ceil() as usize + 2 * margin;
    let mut coverage = vec![0.0_f32; width * height];
    let atlas = ctx.fonts(|fonts| fonts.image());
    for placed in &galley.rows {
        for glyph in &placed.row.glyphs {
            let uv = glyph.uv_rect;
            if uv.is_nothing() {
                continue;
            }
            let corner = (placed.pos.to_vec2() + glyph.pos.to_vec2() + uv.offset) * ppp;
            let (left, top) = (
                corner.x.round() as isize + margin as isize,
                corner.y.round() as isize + margin as isize,
            );
            for v in uv.min[1]..uv.max[1] {
                for u in uv.min[0]..uv.max[0] {
                    let x = left + (u - uv.min[0]) as isize;
                    let y = top + (v - uv.min[1]) as isize;
                    if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
                        continue;
                    }
                    let a = f32::from(atlas.pixels[v as usize * atlas.size[0] + u as usize].a())
                        / 255.0;
                    let cell = &mut coverage[y as usize * width + x as usize];
                    *cell = cell.max(a);
                }
            }
        }
    }
    // Under each other, the first on top: premultiplied "over".
    let mut out = vec![[0.0_f32; 4]; width * height];
    for (blur, drop, colour, opacity) in TITLE_SHADOWS.iter().rev() {
        let blurred = gaussian(&coverage, width, height, blur / 2.0 * ppp);
        let down = (drop * ppp).round() as usize;
        let rgb = [colour.r(), colour.g(), colour.b()].map(|c| f32::from(c) / 255.0);
        for y in 0..height {
            for x in 0..width {
                let a = if y >= down {
                    blurred[(y - down) * width + x] * opacity
                } else {
                    0.0
                };
                let pixel = &mut out[y * width + x];
                for k in 0..3 {
                    pixel[k] = rgb[k] * a + pixel[k] * (1.0 - a);
                }
                pixel[3] = a + pixel[3] * (1.0 - a);
            }
        }
    }
    let to_byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::ColorImage::new(
        [width, height],
        out.iter()
            .map(|[r, g, b, a]| {
                Color32::from_rgba_premultiplied(to_byte(*r), to_byte(*g), to_byte(*b), to_byte(*a))
            })
            .collect(),
    )
}

/// `image` blurred by a Gaussian of `sigma` pixels, across then down.
fn gaussian(image: &[f32], width: usize, height: usize, sigma: f32) -> Vec<f32> {
    let radius = (3.0 * sigma).ceil() as isize;
    let weights: Vec<f32> = (-radius..=radius)
        .map(|k| (-(k * k) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    let weights: Vec<f32> = weights.iter().map(|w| w / total).collect();
    let pass = |source: &[f32], step: (isize, isize)| {
        let mut target = vec![0.0_f32; width * height];
        for y in 0..height as isize {
            for x in 0..width as isize {
                let mut sum = 0.0;
                for (k, weight) in (-radius..=radius).zip(&weights) {
                    let (sx, sy) = (x + k * step.0, y + k * step.1);
                    if sx >= 0 && sy >= 0 && (sx as usize) < width && (sy as usize) < height {
                        sum += source[sy as usize * width + sx as usize] * weight;
                    }
                }
                target[y as usize * width + x as usize] = sum;
            }
        }
        target
    };
    pass(&pass(image, (1, 0)), (0, 1))
}

/// The two-row rule a heading runs on with, the hairline divides by, and the top bar stands
/// on: a rim's top tone over its side tone, `top` its upper edge. `fade` from 1 (solid to
/// the end) towards 0 is how much of it holds before it fades out towards the right.
/// A rule of two rows in `rows`' tones, top first, whole across `span`.
fn rule_rows(
    painter: &egui::Painter,
    span: std::ops::RangeInclusive<f32>,
    top: f32,
    rows: [Color32; 2],
    pixel: f32,
) {
    let row = 1.0_f32.max(pixel);
    for (k, colour) in rows.into_iter().enumerate() {
        let y = top + row * k as f32;
        painter.rect_filled(
            Rect::from_min_max(pos2(*span.start(), y), pos2(*span.end(), y + row)),
            0.0,
            colour,
        );
    }
}

fn rule(
    painter: &egui::Painter,
    span: std::ops::RangeInclusive<f32>,
    top: f32,
    fade: f32,
    pixel: f32,
) {
    let (left, right) = (*span.start(), *span.end());
    let hold = left + (right - left) * fade;
    let row = 1.0_f32.max(pixel);
    for (y, colour) in [(top, theme::RIM_TOP), (top + row, theme::RIM_SIDE)] {
        let mut mesh = egui::Mesh::default();
        let band = Rect::from_min_max(pos2(left, y), pos2(right, y + row));
        if fade >= 1.0 {
            mesh.add_colored_rect(band, colour);
        } else {
            let points = [
                (left, colour),
                (hold, colour),
                (right, Color32::TRANSPARENT),
            ];
            for pair in points.windows(2) {
                let base = mesh.vertices.len() as u32;
                for (x, c) in pair {
                    mesh.colored_vertex(pos2(*x, band.top()), *c);
                    mesh.colored_vertex(pos2(*x, band.bottom()), *c);
                }
                mesh.add_triangle(base, base + 1, base + 3);
                mesh.add_triangle(base, base + 3, base + 2);
            }
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// The rule bent round `outline`, just inside it: its two rows as [`rule_rows`] lays them, the
/// side tone outside and the top tone within, each a pixel, with the half-pixel softness at
/// the edges and between the rows that a sloping line needs.
fn rule_round(outline: &[Pos2], pixel: f32) -> Shape {
    let inside = centroid(outline);
    let row = 1.0_f32.max(pixel);
    let soft = pixel / 2.0;
    let rows = [
        (-soft, Color32::TRANSPARENT),
        (soft, theme::RIM_SIDE),
        (row - soft, theme::RIM_SIDE),
        (row + soft, theme::RIM_TOP),
        (2.0 * row - soft, theme::RIM_TOP),
        (2.0 * row + soft, Color32::TRANSPARENT),
    ];
    let mut mesh = egui::Mesh::default();
    let count = outline.len() as u32;
    for (depth, colour) in rows {
        for point in offset_path(outline, inside, depth) {
            mesh.colored_vertex(point, colour);
        }
    }
    for band in 0..rows.len() as u32 - 1 {
        for i in 0..count {
            let next = (i + 1) % count;
            let (a, b) = (band * count + i, band * count + next);
            let (c, d) = (a + count, b + count);
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Shape::mesh(mesh)
}

/// A divider inside a panel: the rule, across the panel's width.
pub fn hairline(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), egui::Sense::hover());
    let top = (rect.center().y - 1.0).round_to_pixels(ui.ctx().pixels_per_point());
    rule(
        ui.painter(),
        rect.left()..=rect.right(),
        top,
        1.0,
        pixel_of(ui),
    );
}

// ── The top bar ──────────────────────────────────────────────────────────────

/// The top bar, the Civilopedia's masthead: page navy see-through to the painting, a band
/// between two rules across the window. On the window's centre line the tile - a hexagon as
/// tall as the band, its points on the rules - and set out from it either side the wordmark,
/// `before` and `after`, in the headings' gold and glow; `corner` at the left end. The band
/// right of the wordmark is left free: [`HeaderTile::room`], for the links.
///
/// The tile itself is painted by what this returns, after the page, so nothing that scrolls
/// under the bar is drawn over it.
pub fn header(
    ui: &mut egui::Ui,
    [before, emblem, after]: [&str; 3],
    corner: Option<&str>,
) -> HeaderTile {
    let label = format!("{before} {emblem} {after}");
    let (whole, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), TOP_BAR), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
    // What comes next - the page that scrolls - begins at the bar's lower rule, not a row's
    // spacing below it: the spacing would be a strip under the bar that nothing scrolls into.
    ui.add_space(-ui.spacing().item_spacing.y);
    let ppp = ui.ctx().pixels_per_point();
    let bar = whole;
    let centre = pos2(bar.center().x.round_to_pixels(ppp), bar.center().y);
    let half_width = TILE_RADIUS * HEX_WIDTH_RATIO;
    let painter = ui.painter();
    painter.rect_filled(bar, 0.0, theme::chrome_glass());
    // Equal rules at the top and the foot, whole across the window, the top one turned over
    // so each has its bright row toward the bar (the Civilopedia's masthead, 2026-11-24/25).
    rule_rows(
        painter,
        bar.left()..=bar.right(),
        bar.top(),
        [theme::RIM_SIDE, theme::RIM_TOP],
        pixel_of(ui),
    );
    rule(
        painter,
        bar.left()..=bar.right(),
        bar.bottom() - RIM,
        1.0,
        pixel_of(ui),
    );

    let set = |text: String| {
        egui::WidgetText::from(
            egui::RichText::new(text)
                .size(WORD_SIZE)
                .extra_letter_spacing(WORD_TRACKING),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Heading,
        )
    };
    // The words as a nameplate sets them, spaced capitals; lit as the page's headings are.
    let before = set(before.to_uppercase());
    let after = set(after.to_uppercase());
    let word = |galley: &Arc<egui::Galley>, x: f32| {
        let at = pos2(x, centre.y - galley.size().y / 2.0 + TEXT_DROP).round_to_pixels(ppp);
        heading_glow(ui, galley, at);
        painter.galley_with_override_text_color(at, galley.clone(), theme::HEADING);
    };
    // The tile on the window's centre line, the words set out from it either side (owner,
    // 2026-11-30): the page's axis runs through the tile and the main button, though
    // "CIVILIZATION 5" is longer than "INSTALLER". The tracking leaves its air after the last
    // letter too, which the word before the tile gives back.
    word(
        &before,
        centre.x - half_width - TILE_GAP - before.size().x + WORD_TRACKING,
    );
    let after_at = centre.x + half_width + TILE_GAP;
    word(&after, after_at);

    if let Some(corner) = corner {
        let font = egui::TextStyle::Small.resolve(ui.style());
        painter.text(
            pos2(bar.left() + f32::from(PAGE_MARGIN), centre.y),
            egui::Align2::LEFT_CENTER,
            corner,
            font,
            theme::PARCHMENT_DIM,
        );
    }
    let room = Rect::from_min_max(
        pos2(
            after_at + after.size().x - WORD_TRACKING + BESIDE_WORDS,
            bar.top() + RIM,
        ),
        pos2(bar.right() - f32::from(PAGE_MARGIN), bar.bottom() - RIM),
    );
    // Under the pointer the tile says what its letters stand for.
    let tile = Rect::from_center_size(centre, vec2(2.0 * half_width, 2.0 * TILE_RADIUS));
    ui.interact(tile, response.id.with("tile"), egui::Sense::hover())
        .tip(emblem_tip(&[emblem]));
    HeaderTile {
        centre,
        emblem: emblem.to_owned(),
        room,
        bar,
    }
}

/// The air between the wordmark and what the band holds to its right.
const BESIDE_WORDS: f32 = 18.0;
/// The knob that rides the bar's lower rule: how short it may get, how far it stands out of
/// the rule above and below, and how far from the rule the pointer still takes hold of it.
const KNOB_SHORTEST: f32 = 28.0;
const KNOB_PROUD: f32 = 2.0;
const KNOB_REACH: f32 = 7.0;

/// The scroll knob of what is in `room` of the top bar - [`HeaderTile::room`], or that run on
/// to the window's edge - riding the bar's lower rule (owner, 2026-12-01): `whole` is how wide
/// what scrolls there is, `offset` how far it is scrolled. A brighter length of the rule, as long as the share that shows, dragged along
/// it or sent to where the rule is clicked. Nothing when all of it shows. Returns whether it
/// moved `offset`.
pub fn bar_scroll_knob(ui: &mut egui::Ui, room: Rect, whole: f32, offset: &mut f32) -> bool {
    let shown = room.width();
    if whole <= shown + 0.5 || shown <= KNOB_SHORTEST {
        return false;
    }
    let ppp = ui.ctx().pixels_per_point();
    let rule = room.bottom();
    let length = (shown * shown / whole).max(KNOB_SHORTEST);
    let (travel, most) = (shown - length, whole - shown);
    let reach = Rect::from_min_max(
        pos2(room.left(), rule - KNOB_REACH),
        pos2(room.right(), rule + RIM + KNOB_REACH),
    );
    let response = ui
        .interact(
            reach,
            ui.id().with("bar-scroll-knob"),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let before = *offset;
    if response.dragged() {
        *offset += response.drag_delta().x * most / travel;
    } else if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        *offset = (at.x - room.left() - length / 2.0) / travel * most;
    }
    *offset = offset.clamp(0.0, most);
    let left = room.left() + travel * (*offset / most);
    let knob = Rect::from_min_max(
        pos2(left, rule - KNOB_PROUD),
        pos2(left + length, rule + RIM + KNOB_PROUD),
    )
    .round_to_pixels(ppp);
    let held = response.hovered() || response.dragged();
    let painter = ui.painter();
    painter.rect_filled(knob.expand(1.0), 3.0, Color32::from_black_alpha(150));
    painter.rect_filled(
        knob,
        2.0,
        if held { theme::HEADING } else { theme::GOLD_BRIGHT },
    );
    (*offset - before).abs() > f32::EPSILON
}

/// How wide the fade is at an end of the top bar's row where more of it lies beyond, and how
/// much of it, at the end, is solid.
const CUE_FADE: f32 = 64.0;
const CUE_SOLID: f32 = 22.0;
/// The chevron in it: half its height, its depth, and how far in from the end it stands.
const CUE_HALF: f32 = 5.0;
const CUE_DEPTH: f32 = 4.0;
const CUE_IN: f32 = 11.0;

/// The sign that the top bar's row goes on past an end of `room` (owner, 2026-12-09): the row
/// fades into the bar there, with a small gold chevron pointing on, in the knob's gold on its
/// dark edge. A click on the fade glides the row to that end. `whole` and `offset` are as
/// [`bar_scroll_knob`] takes them. Nothing at an end the row is already at. Returns whether it
/// moved `offset`.
pub fn bar_scroll_cues(ui: &mut egui::Ui, room: Rect, whole: f32, offset: &mut f32) -> bool {
    let most = whole - room.width();
    if most <= 0.5 || room.width() <= 3.0 * CUE_FADE {
        return false;
    }
    let glide_key = ui.id().with("bar-scroll-glide");
    let now = ui.input(|input| input.time);
    let before = *offset;
    // A glide under way, set by a click: from, to, and when it began.
    if let Some((from, to, start)) = ui.data(|data| data.get_temp::<(f32, f32, f64)>(glide_key)) {
        let t = ((now - start) as f32 / crate::motion::GLIDE).min(1.0);
        *offset = from + (to - from) * crate::motion::ease(t);
        if t >= 1.0 {
            ui.data_mut(|data| data.remove::<(f32, f32, f64)>(glide_key));
        } else {
            ui.ctx().request_repaint();
        }
    }
    *offset = offset.clamp(0.0, most);
    let ppp = ui.ctx().pixels_per_point();
    // The knob's reach, along the lower rule, is left to the knob.
    let hit_bottom = room.bottom() - KNOB_REACH;
    for (end, more, toward) in [
        (room.right(), *offset < most - 0.5, most),
        (room.left(), *offset > 0.5, 0.0),
    ] {
        if !more {
            continue;
        }
        let inward = if end > room.center().x { -1.0 } else { 1.0 };
        let deep = end + inward * CUE_FADE;
        let fade = Rect::from_x_y_ranges(end.min(deep)..=end.max(deep), room.y_range());
        let response = ui
            .interact(
                fade.with_max_y(hit_bottom),
                ui.id().with(("bar-scroll-cue", toward > 0.0)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            ui.data_mut(|data| data.insert_temp(glide_key, (*offset, toward, now)));
            ui.ctx().request_repaint();
        }
        let painter = ui.painter();
        // Clear where the row begins to go, and the bar's own navy under the chevron.
        let solid = theme::PAGE_NAVY;
        let stops = [
            (deep, Color32::TRANSPARENT),
            (end + inward * CUE_SOLID, solid),
            (end, solid),
        ];
        let mut mesh = egui::Mesh::default();
        for (x, colour) in stops {
            mesh.colored_vertex(pos2(x, fade.top()), colour);
            mesh.colored_vertex(pos2(x, fade.bottom()), colour);
        }
        for step in 0..2 {
            let base = 2 * step;
            mesh.add_triangle(base, base + 1, base + 3);
            mesh.add_triangle(base, base + 3, base + 2);
        }
        painter.add(Shape::mesh(mesh));
        // The chevron points away from the row's middle: on, to what is out of sight.
        let tip = pos2(end + inward * CUE_IN, room.center().y).round_to_pixels(ppp);
        let back = tip.x + inward * CUE_DEPTH;
        let chevron = vec![
            pos2(back, tip.y - CUE_HALF),
            tip,
            pos2(back, tip.y + CUE_HALF),
        ];
        let lit = response.hovered();
        painter.add(Shape::line(
            chevron.clone(),
            Stroke::new(4.0, Color32::from_black_alpha(150)),
        ));
        painter.add(Shape::line(
            chevron,
            Stroke::new(2.0, if lit { theme::HEADING } else { theme::GOLD_BRIGHT }),
        ));
    }
    (*offset - before).abs() > f32::EPSILON
}

/// What `show` shows - a scroll area - with its bars in the gold of the top bar's knob, at rest
/// and lit under the pointer the same, so a player who has seen one knows the other (owner,
/// 2026-12-09). egui paints a bar's handle in the widgets' lettering colour, so that is gold
/// while the area is shown; the area's contents take their own back first, through
/// [`GoldBars::inside`].
pub fn gold_bars<R>(ui: &mut egui::Ui, show: impl FnOnce(&mut egui::Ui, &GoldBars) -> R) -> R {
    let own = ui.style().clone();
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.fg_stroke.color = theme::GOLD_BRIGHT;
    widgets.hovered.fg_stroke.color = theme::HEADING;
    widgets.active.fg_stroke.color = theme::HEADING;
    let shown = show(ui, &GoldBars(own.clone()));
    ui.set_style(own);
    shown
}

/// The style a [`gold_bars`] area's contents are to have.
pub struct GoldBars(Arc<egui::Style>);

impl GoldBars {
    /// The contents' own style back: the first thing inside the area.
    pub fn inside(&self, ui: &mut egui::Ui) {
        ui.set_style(self.0.clone());
    }
}

/// The top bar's tile, to be painted once the page under it has been: see [`header`].
#[must_use = "the tile is painted after the page, over it"]
pub struct HeaderTile {
    centre: Pos2,
    emblem: String,
    room: Rect,
    /// The band, for its rules to be laid again over the tile's points.
    bar: Rect,
}

impl HeaderTile {
    /// The band right of the wordmark, between the two rules: free, for the links.
    pub fn room(&self) -> Rect {
        self.room
    }

    /// Paint the tile: the Civilopedia logo's enamel with the emblem engraved on it, inside
    /// one clean gold line - the rules' own, row for row, which its points touch: the darker
    /// row outside, the bright one toward what it holds. No frames and no marks: those are
    /// the main button's, and say that a thing turns and can be pressed (owner, 2026-12-01).
    pub fn paint(&self, ui: &egui::Ui) {
        let centre = self.centre;
        hex_emblem(ui, centre, TILE_RADIUS, &self.emblem);
        // The rules again across the tile's width, over its points: they run on unbroken, and
        // the tile's line - darker outside - leaves no dark pixels on them where its points
        // meet them (owner, 2026-12-01).
        let pixel = pixel_of(ui);
        let reach = TILE_RADIUS * HEX_WIDTH_RATIO + RIM;
        let span = centre.x - reach..=centre.x + reach;
        let painter = ui.painter();
        rule_rows(
            painter,
            span.clone(),
            self.bar.top(),
            [theme::RIM_SIDE, theme::RIM_TOP],
            pixel,
        );
        rule(painter, span, self.bar.bottom() - RIM, 1.0, pixel);
    }
}

/// The hex with `emblem` engraved on it, `radius` to its points: the top bar's tile, and - with
/// "VP" - the program's icon (`assets/icon/VP_logo.png`, rendered from this by
/// `the_program_icon_is_the_top_bars_hex`).
pub fn hex_emblem(ui: &egui::Ui, centre: Pos2, radius: f32, emblem: &str) {
    let outline = hexagon(centre, radius);
    ui.painter().add(Shape::Vec(vec![
        // Whole to the outline, and under the line: nothing shows through at its edge.
        logo_enamel(centre, radius),
        rule_round(&outline, pixel_of(ui)),
    ]));
    // The letters are fitted to a share of the face between the line's flat sides, so a wide
    // emblem clears the line as a narrow one does.
    let face = radius * HEX_WIDTH_RATIO - RIM;
    engrave(ui, centre, face * TILE_LETTERS, &[emblem]);
}

/// The hex's width over its height: what the program's icon is cut to.
pub const HEX_ASPECT: f32 = HEX_WIDTH_RATIO;

/// How far below the line box's centre the capitals' optical centre falls.
const TEXT_DROP: f32 = 1.0;
/// The wordmark's words: size and tracking.
const WORD_SIZE: f32 = 17.0;
const WORD_TRACKING: f32 = 2.5;
/// The air between the tile's corners and the words.
const TILE_GAP: f32 = 12.0;
/// The glass the emblem's letters are fitted to, as a share of the tile's face: more than the
/// face, since letters are wider than tall and a hexagon is widest at their height - large, and
/// near the line at the sides (owner, 2026-12-01).
const TILE_LETTERS: f32 = 1.16;

// ── Progress ─────────────────────────────────────────────────────────────────

/// How far a progress bar's fill sits inside its trough: clear of the 2 px rim by a pixel.
const FRAME_INSET: f32 = 3.0;

/// The progress bar: a well with the panel rim. `Some(fraction)` draws the gold fill from the
/// left, lit from above as the rims are; `None` draws diagonal stripes across the whole
/// trough - working, but with nothing to measure. Never animated, so a still render is a
/// faithful picture of it.
pub fn progress(ui: &mut egui::Ui, fraction: Option<f32>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.add(rimmed_box(ui, rect, RADIUS, theme::WELL_NAVY, Tones::PANEL));

    let trough = rect.shrink(FRAME_INSET);
    match fraction {
        Some(fraction) => {
            let filled = fraction.clamp(0.0, 1.0) * trough.width();
            if filled >= 1.0 {
                let fill = Rect::from_min_size(trough.min, vec2(filled, trough.height()));
                // Gold, brightest along its top, as the rim is.
                let mut mesh = egui::Mesh::default();
                for (y, colour) in [
                    (fill.top(), theme::GOLD_BRIGHT),
                    (fill.bottom(), theme::GOLD_DARK),
                ] {
                    mesh.colored_vertex(pos2(fill.left(), y), colour);
                    mesh.colored_vertex(pos2(fill.right(), y), colour);
                }
                mesh.add_triangle(0, 1, 3);
                mesh.add_triangle(0, 3, 2);
                painter.add(Shape::mesh(mesh));
            }
        }
        None => {
            // 45° gold stripes, 3 px wide and 9 px apart, clipped to the trough.
            let hatch = painter.with_clip_rect(trough);
            let stripe = Stroke::new(3.0, theme::GOLD.gamma_multiply(0.55));
            let mut x = trough.left() - trough.height();
            while x < trough.right() {
                hatch.line_segment(
                    [
                        pos2(x, trough.bottom()),
                        pos2(x + trough.height(), trough.top()),
                    ],
                    stripe,
                );
                x += 9.0;
            }
        }
    }
}

// ── Buttons and fields ───────────────────────────────────────────────────────

/// The primary action: minimum 150 × 30 px, its label a size up. A plain egui button
/// underneath, so AccessKit still sees a button with a label.
pub fn primary_button(ui: &mut egui::Ui, enabled: bool, label: &str) -> egui::Response {
    sized_primary_button(ui, enabled, label, vec2(150.0, 30.0))
}

/// The page's one big button - Install, Update or Play: a medallion, after the round crest of
/// the game's new-technology screen (owner, 2026-11-30). Two frames of one make, one inside
/// the other, round a shaded face with the label in spaced capitals. Each frame carries the
/// rays' outlines as marks across its band, and at rest the two stand turned out of line, one
/// each way; when the game is started they turn into line with the rays, and the tracery
/// runs out from them and in ([`ray_tracery_on`]). A rule runs out from it either side, and
/// it is the sun of the card's [`RayField`]. A screen reader reads a button with its label;
/// the capitals are only drawn.
///
/// A `caption` is set into the rules, its two halves either side of the button in the gap
/// between the rays that leave it level, where it hides none of them (owner, 2026-12-05: a
/// broad line under the button blocked a lot of the rays). Read as `spoken`. Whether it was:
/// a half wider than its rule is not, and the caller says it some other way.
pub fn main_button(
    ui: &mut egui::Ui,
    enabled: bool,
    label: &str,
    caption: Option<&Caption<'_>>,
) -> (egui::Response, bool) {
    ui.add_enabled_ui(enabled, |ui| plaque_button(ui, label, caption)).inner
}

/// Words on the main button's rules: what the game is doing, said short, either side.
pub struct Caption<'a> {
    /// Ends at the left of the button.
    pub left: &'a str,
    /// Begins at the right of it.
    pub right: &'a str,
    /// The whole of it as a sentence, for a screen reader, or for a line under the button.
    pub spoken: &'a str,
    pub colour: Color32,
}

/// A caption's size, and the room between its words and the rule they break.
const CAPTION_SIZE: f32 = 14.0;
const CAPTION_GAP: f32 = 8.0;

/// The medallion: the radius of its outer frame, and the width of a frame's band. The two
/// frames lie against each other, nothing between them (owner, 2026-11-30): in line, their
/// marks are one line. Inside the inner frame is its face.
const MEDAL_RADIUS: f32 = 84.0;
const MEDAL_BAND: f32 = 9.0;
/// The strips of the frames' two pieces: how round a strip's end is, in points; how far down
/// from the outer frame's edge the ends of the outer frame's three strips begin, the longest
/// first; and the line round each strip.
const STRIP_ROUND: f32 = 3.0;
const STRIP_ENDS: [f32; 3] = [2.0 * MEDAL_BAND - STRIP_ROUND, 9.5, 4.0];
const STRIP_LINE: f32 = 0.8;
/// How far each frame stands turned at rest from where its marks meet the rays' edges, in
/// degrees: the outer frame clockwise, the inner one as far the other way. The marks are half
/// a ray's pitch apart, so eight of those and three quarters - 78.75 degrees - leaves the two
/// frames' marks half a step from each other, as far out of line as they can be, and a long way
/// to travel into line (owner, 2026-12-02: much bigger than the 20.25 degrees before; 79 of
/// the three shown). Each frame's pieces lie across both frames, so the two may turn less than
/// a quarter turn each: further, a piece would pass through the other frame's.
const MEDAL_REST_TURN: f32 = 8.75 * RAY_PITCH_ANGLE / 2.0;
/// How long the frames take to catch up with an install's share when it moves on: smooth
/// over the steps of a first install, which jump.
const MEDAL_FOLLOW_TIME: f32 = 0.6;
/// How long the frames take to turn into line once the game is started, in seconds. The
/// tracery begins when they have.
const MEDAL_TURN_TIME: f32 = 0.7;
/// The rules either side of it: how far each keeps from the medallion, and from the panel's
/// edge.
const PLAQUE_RULE_ENDS: [f32; 2] = [16.0, 22.0];
/// The label's sizes, largest first: the largest at which it lies inside the face is used.
const MEDAL_TEXT: [f32; 6] = [20.0, 18.0, 16.0, 15.0, 14.0, 13.0];
/// The room between the label's capitals, as a share of their size.
const MEDAL_TRACKING: f32 = 0.14;
/// The room kept between the label and the inner frame.
const MEDAL_PADDING: f32 = 7.0;

/// The radius of the medallion's face.
fn medal_face() -> f32 {
    MEDAL_RADIUS - 2.0 * MEDAL_BAND
}

/// The medallion as it was drawn this frame: what the rays start from.
#[derive(Clone)]
struct PlaqueDrawn {
    /// The square it stands in.
    rect: Rect,
    /// The place kept over its face and its label for the tracery inside it, which runs in
    /// to its very middle, over the label; nothing while it is out of sight.
    within: Option<egui::layers::ShapeIdx>,
}

fn plaque_id() -> egui::Id {
    egui::Id::new("civ5vp-plaque")
}

fn plaque_button(
    ui: &mut egui::Ui,
    label: &str,
    caption: Option<&Caption<'_>>,
) -> (egui::Response, bool) {
    let enabled = ui.is_enabled();
    let face = medal_face();
    let (caps, size) = medal_caption(ui, &label.to_uppercase(), face - MEDAL_PADDING);
    let (row, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), 2.0 * MEDAL_RADIUS),
        egui::Sense::hover(),
    );
    let ppp = ui.ctx().pixels_per_point();
    let pixel = pixel_of(ui);
    let rect = Rect::from_center_size(row.center(), egui::Vec2::splat(2.0 * MEDAL_RADIUS))
        .round_to_pixels(ppp);
    let centre = rect.center();
    // Round to the pointer too: in a corner of the square it stands in, the pointer is not
    // on it. Only then - a press from the keyboard or a screen reader, the pointer anywhere
    // else, is a press.
    let over = ui
        .ctx()
        .pointer_latest_pos()
        .is_none_or(|at| !rect.contains(at) || at.distance(centre) <= MEDAL_RADIUS);
    let sense = if over {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, ui.id().with("plaque"), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let lit = ui.ctx().animate_bool_with_time(
        response.id.with("lit"),
        enabled && ((response.hovered() && over) || response.has_focus()),
        crate::motion::GLIDE * 2.5,
    );
    let drawn = |within| PlaqueDrawn { rect, within };
    let middle = (centre.y - pixel.max(1.0)).round_to_pixels(ppp);
    let (left, right) = (ui.max_rect().left(), ui.max_rect().right());
    let mut spans = [
        (left + PLAQUE_RULE_ENDS[1], rect.left() - PLAQUE_RULE_ENDS[0]),
        (rect.right() + PLAQUE_RULE_ENDS[0], right - PLAQUE_RULE_ENDS[1]),
    ];
    // The caption's halves, each by the button, the rule going on beyond it: only both, each
    // on its own rule, or neither.
    let font = egui::FontId::proportional(CAPTION_SIZE);
    let halves = caption.and_then(|caption| {
        let [on_left, on_right] = [caption.left, caption.right]
            .map(|text| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), caption.colour));
        let fits = |galley: &Arc<egui::Galley>, (from, to): (f32, f32)| {
            galley.size().x <= to - from
        };
        (fits(&on_left, spans[0]) && fits(&on_right, spans[1])).then_some((on_left, on_right))
    });
    if let (Some(caption), Some((on_left, on_right))) = (caption, &halves) {
        let row_height = 1.0_f32.max(pixel);
        let top = middle + row_height - on_left.size().y / 2.0;
        let at_left = pos2(spans[0].1 - on_left.size().x, top).round_to_pixels(ppp);
        let at_right = pos2(spans[1].0, top).round_to_pixels(ppp);
        let words = Rect::from_min_size(at_left, on_left.size())
            .union(Rect::from_min_size(at_right, on_right.size()));
        let said = ui.interact(words, ui.id().with("plaque-caption"), egui::Sense::hover());
        said.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Label, true, caption.spoken)
        });
        if ui.is_rect_visible(row) {
            // Not muted with a button that is off: it says what to do while the game starts.
            let painter = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(ui.clip_rect());
            for (at, galley) in [(at_left, on_left), (at_right, on_right)] {
                if !galley.is_empty() {
                    painter.galley(at, Arc::clone(galley), caption.colour);
                }
            }
        }
        if !on_left.is_empty() {
            spans[0].1 = at_left.x - CAPTION_GAP;
        }
        if !on_right.is_empty() {
            spans[1].0 = at_right.x + on_right.size().x + CAPTION_GAP;
        }
    }
    let captioned = halves.is_some();
    if !ui.is_rect_visible(row) {
        ui.ctx()
            .data_mut(|data| data.insert_temp(plaque_id(), drawn(None)));
        return (response, captioned);
    }
    let pressed = response.is_pointer_button_down_on() && over;
    // Off, it is drawn as at rest and the disabled ui mutes all of it by one share (egui's
    // disabled_alpha): face, painting, frames, channels, pieces and label alike (owner,
    // 2026-12-06: each part dimmed by its own amount, and the whole looked inconsistent).
    let tones = if over && enabled { tones_for(&response) } else { Tones::PANEL };
    let mut shapes = Vec::new();

    // A rule either side, at the middle of its height, touching neither it nor the panel's
    // rim, plain at both ends: they lie in the gap between the two rays that leave it level.
    for (from, to) in spans {
        if to - from > 12.0 {
            rule(ui.painter(), from..=to, middle, 1.0, pixel);
        }
    }
    // The face: the buttons' shaded fill, lighter under the pointer, sunk while pressed.
    let fill = {
        let base = lerp(theme::RAISED_NAVY, theme::RAISED_HOVER, lit);
        if pressed { lerp(base, theme::PANEL_NAVY, 0.5) } else { base }
    };
    let ground = face + RIM;
    shapes.push(shaded_fill(
        Rect::from_center_size(centre, egui::Vec2::splat(2.0 * ground)),
        [ground; 4],
        fill,
        true,
        ppp,
    ));
    // On it, with the game's art to hand, this release's wonder: a circle of its painting,
    // darkened for the label to stand on - less under the pointer, more while pressed.
    let wonder = art(ui.ctx()).and_then(|art| art.wonder);
    if let Some(wonder) = &wonder {
        let light = if pressed {
            WONDER_LIGHT[0]
        } else {
            WONDER_LIGHT[1] + (WONDER_LIGHT[2] - WONDER_LIGHT[1]) * lit
        };
        shapes.push(painted_disc(wonder.id(), centre, face + 0.5, light, pixel));
    }
    // The two frames, each turned its own way by as much as they are out of line.
    let turn = (MEDAL_REST_TURN * (1.0 - medal_aligned(ui.ctx()))).to_radians();
    medal_frames_drawn(&mut shapes, centre, turn, tones, lit, ppp);

    // The label, in spaced capitals over a dark drop, a pixel lower while pressed.
    let colour = lerp(theme::PARCHMENT_BRIGHT, theme::HEADING, lit);
    let galley = plaque_label(ui, &caps, colour, size);
    let drop = plaque_label(ui, &caps, Color32::from_black_alpha(200), size);
    // Centred lines: the galley hangs from the middle of its top edge.
    let at = pos2(
        centre.x,
        centre.y - galley.size().y / 2.0 + if pressed { 1.0 } else { 0.0 },
    )
    .round_to_pixels(ppp);
    ui.painter().extend(shapes);
    // Over a painting, which may be as light as the label, the drop is a black shadow down
    // and to the right, three pixels deep, and a thin black edge on the other sides.
    let drops: &[egui::Vec2] = if wonder.is_some() {
        &[
            vec2(-1.0, 0.0),
            vec2(0.0, -1.0),
            vec2(3.0, 3.0),
            vec2(2.0, 3.0),
            vec2(2.0, 2.0),
            vec2(1.0, 2.0),
            vec2(1.0, 1.0),
            vec2(0.0, 1.0),
            vec2(1.0, 0.0),
        ]
    } else {
        &[vec2(0.0, 1.0)]
    };
    for &by in drops {
        ui.painter()
            .add(Shape::galley(at + by, Arc::clone(&drop), Color32::BLACK));
    }
    ui.painter().add(Shape::galley(at, galley, colour));
    // The frames' marks and pieces, lit while the game is on; and over them and the label the
    // rays' place inside the medallion. They run from its very middle and cover the word
    // (owner, 2026-11-30): while the game is on the button is not one to press, and the lines
    // over it say so. The pieces lie under them, the rays running across (2026-12-05).
    medal_tracery(ui, centre);
    let within = ui.painter().add(Shape::Noop);
    ui.ctx()
        .data_mut(|data| data.insert_temp(plaque_id(), drawn(Some(within))));
    (response, captioned)
}

/// How much of a wonder's painting's light the face shows, of 1: pressed, at rest, and under
/// the pointer. Off, as at rest, muted with the rest of the medallion.
const WONDER_LIGHT: [f32; 3] = [0.6, 0.82, 1.0];

/// A disc of `texture`, the circle that fits its square, `radius` round `centre`, at `light`
/// of its brightness, feathered a pixel at its edge.
fn painted_disc(
    texture: egui::TextureId,
    centre: Pos2,
    radius: f32,
    light: f32,
    pixel: f32,
) -> Shape {
    const STEPS: u32 = 96;
    let tint = Color32::from_gray((255.0 * light.clamp(0.0, 1.0)).round() as u8);
    let mut mesh = egui::Mesh::with_texture(texture);
    let middle = pos2(0.5, 0.5);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: centre,
        uv: middle,
        color: tint,
    });
    // The rim of the picture, and a clear ring a pixel outside it showing the same edge.
    for (out, colour) in [(0.0, tint), (pixel, Color32::TRANSPARENT)] {
        for step in 0..STEPS {
            let angle = std::f32::consts::TAU * step as f32 / STEPS as f32;
            let reach = vec2(angle.sin(), -angle.cos());
            mesh.vertices.push(egui::epaint::Vertex {
                pos: centre + reach * (radius - pixel / 2.0 + out),
                uv: middle + reach * 0.5,
                color: colour,
            });
        }
    }
    for step in 0..STEPS {
        let next = (step + 1) % STEPS;
        let (a, b) = (1 + step, 1 + next);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + STEPS, b + STEPS);
        mesh.add_triangle(a, b + STEPS, b);
    }
    Shape::mesh(mesh)
}

/// The two frames: each one's outer radius, and how far it is turned - the outer one
/// anticlockwise by `turn`, the inner one as far the other way.
fn medal_frames(turn: f32) -> [(f32, f32); 2] {
    [(MEDAL_RADIUS, -turn), (MEDAL_RADIUS - MEDAL_BAND, turn)]
}

/// How far the medallion's frames have turned into line with the rays: 0 at rest, 1 in line.
/// When the game is started they turn - from rest, gathering speed, to a dead stop as the
/// pieces they carry fit into each other - and when it is closed they turn back the same way
/// in reverse, last of all, once the tracery has run back into them.
///
/// An install turns them too, in proportion to how far it has come, and leaves them in line
/// when it finishes (owner, 2026-12-02): the game started after it only lights them. Once the
/// game's own turn has them in line, the install's is let go, so closing the game turns them
/// back to rest as before.
fn medal_aligned(ctx: &egui::Context) -> f32 {
    let target = ctx.data(|data| data.get_temp::<f32>(install_turn_id()).unwrap_or(0.0));
    let by_install = ctx.animate_value_with_time(install_turn_id(), target, MEDAL_FOLLOW_TIME);
    let Some((elapsed, _, _)) = tracery_now(ctx) else {
        return by_install;
    };
    let share = (elapsed / MEDAL_TURN_TIME).clamp(0.0, 1.0);
    let by_game = share * share * (1.5 - 0.5 * share * share);
    if by_game >= 1.0 && target > 0.0 {
        ctx.data_mut(|data| data.insert_temp(install_turn_id(), 0.0_f32));
        // In line now by the game's turn: nothing to glide back from.
        let _ = ctx.animate_value_with_time(install_turn_id(), 0.0, 0.0);
    }
    by_game.max(by_install)
}

fn install_turn_id() -> egui::Id {
    egui::Id::new("civ5vp-medal-install-turn")
}

/// How far an install has turned the main button's frames into line: 0 at rest, 1 in line.
/// The page sets it while an install runs, 1 when one finishes, and 0 when one fails, is
/// cancelled, or an uninstall begins.
pub fn turn_frames_by_install(ctx: &egui::Context, share: f32) {
    ctx.data_mut(|data| data.insert_temp(install_turn_id(), share.clamp(0.0, 1.0)));
}

/// How far the frames stand in line, 0 to 1. For the tests, which cannot see them turn.
pub fn frames_in_line(ctx: &egui::Context) -> f32 {
    medal_aligned(ctx)
}

/// The angles of a frame's marks, clockwise from straight up: the two edges of every ray,
/// the frame turned by `turn`.
fn medal_marks(turn: f32) -> impl Iterator<Item = f32> {
    let step = RAY_PITCH_ANGLE.to_radians() / 2.0;
    (0..4 * RAYS_A_SIDE).map(move |mark| step * (mark as f32 + 0.5) + turn)
}

/// A point `radius` from `centre` at `angle`, clockwise from straight up.
fn on_circle(centre: Pos2, radius: f32, angle: f32) -> Pos2 {
    centre + radius * vec2(angle.sin(), -angle.cos())
}

/// The medallion's two frames round `centre`, each turned its own way by `turn`: two sunk
/// bands, each under the rim's gold line, a finer line round the face; the rays' outlines as
/// marks across each band, which meet as one line when the frames are in line; and the
/// two pieces that fit.
fn medal_frames_drawn(
    shapes: &mut Vec<Shape>,
    centre: Pos2,
    turn: f32,
    tones: Tones,
    lit: f32,
    ppp: f32,
) {
    let pixel = 1.0 / ppp;
    let square = |radius: f32| Rect::from_center_size(centre, egui::Vec2::splat(2.0 * radius));
    let quiet = Tones::PANEL;
    // The channels the rays run through, lighter than the band between them, turning with
    // their frame (owner, 2026-12-05: they say what the rays will do).
    let channel = theme::QUIET_TOP
        .lerp_to_gamma(theme::GOLD, 0.5)
        .gamma_multiply(MEDAL_CHANNEL + 0.04 * lit);
    for (outer, turned) in medal_frames(turn) {
        shapes.push(ring(
            centre,
            outer - RIM / 2.0,
            outer - MEDAL_BAND,
            Color32::from_black_alpha(96),
            pixel,
        ));
        shapes.push(medal_channels(centre, outer - RIM / 2.0, outer - MEDAL_BAND, turned, channel));
        shapes.push(rim(&rounded(square(outer), outer, ppp), tones, pixel));
    }
    let line = quiet.side.gamma_multiply(0.55 + 0.3 * lit);
    shapes.push(Shape::circle_stroke(
        centre,
        medal_face() + 0.5,
        Stroke::new(1.0, line),
    ));
    // Over the rims: a mark runs from its frame's outer line to its inner edge, where the
    // other frame's begins.
    let mark = Stroke::new(
        TRACERY_EDGE_LINE,
        quiet.side.gamma_multiply(0.6 + 0.25 * lit),
    );
    for (outer, turn) in medal_frames(turn) {
        for angle in medal_marks(turn) {
            shapes.push(Shape::line_segment(medal_mark(centre, outer, angle), mark));
        }
    }
    let (top, bottom) = (centre.y - MEDAL_RADIUS, centre.y + MEDAL_RADIUS);
    let gold = |at: Pos2| {
        let tone = tones.at(at.y, top, bottom);
        lerp(tone, theme::GOLD_BRIGHT, 0.35 * lit)
    };
    medal_strips(shapes, centre, turn, &gold, Color32::from_black_alpha(215));
}

/// How strongly the rays' channels across the frames show their colour.
const MEDAL_CHANNEL: f32 = 0.16;

/// The channels across a frame's band from `outer` in to `inner`, turned `turn`: between the
/// marks that are a ray's edges, where the ray runs once the frames are in line.
fn medal_channels(centre: Pos2, outer: f32, inner: f32, turn: f32, colour: Color32) -> Shape {
    const STEPS: u32 = 8;
    let half = RAY_PITCH_ANGLE.to_radians() / 4.0;
    let mut mesh = egui::Mesh::default();
    for ray in 0..2 * RAYS_A_SIDE {
        let middle = RAY_PITCH_ANGLE.to_radians() * (ray as f32 + 0.5) + turn;
        let base = mesh.vertices.len() as u32;
        for step in 0..=STEPS {
            let angle = middle - half + 2.0 * half * step as f32 / STEPS as f32;
            mesh.colored_vertex(on_circle(centre, outer, angle), colour);
            mesh.colored_vertex(on_circle(centre, inner, angle), colour);
        }
        for step in 0..STEPS {
            let corner = base + 2 * step;
            mesh.add_triangle(corner, corner + 1, corner + 3);
            mesh.add_triangle(corner, corner + 3, corner + 2);
        }
    }
    Shape::mesh(mesh)
}

/// A mark across the frame whose outer edge is `outer` from `centre`, at `angle`: from just
/// inside its rim to its inner edge.
fn medal_mark(centre: Pos2, outer: f32, angle: f32) -> [Pos2; 2] {
    let from = if outer >= MEDAL_RADIUS { outer - RIM - 1.0 } else { outer };
    let to = (outer - MEDAL_BAND).max(medal_face() + 1.5);
    [on_circle(centre, from, angle), on_circle(centre, to, angle)]
}

/// The frames' two pieces, after the owner's sketch (2026-11-30; before it diamonds,
/// catches, a handshake and praying hands): at each end of one diameter a box as tall as the
/// two frames together and as wide as the gap between two of their marks, in four columns,
/// filled by two pieces of three gold strips each. The outer frame's hang from its edge, side
/// by side in the first three columns, each shorter than the one before, each ending in a
/// quarter-round that sweeps down to its left. The inner frame's stand on the face's edge in
/// the last three columns and are what the others leave: each rises to the round end of the
/// strip above it - the last, with none above, to the top - and its foot sweeps under its
/// neighbour the same way. Together they are the whole box, with nothing over.
///
/// Each is fixed to its own frame and lies across both, so the turning frames carry them
/// towards each other, and they fit from that side only: side meets side in all three steps
/// at once, and neither frame can turn further.
///
/// `fill` gives the gold at a point; `edge` is the line round each strip.
fn medal_strips(
    shapes: &mut Vec<Shape>,
    centre: Pos2,
    turn: f32,
    fill: &dyn Fn(Pos2) -> Color32,
    edge: Color32,
) {
    const STEPS: usize = 6;
    let tall = 2.0 * MEDAL_BAND;
    let foot = tall - STRIP_ROUND;
    let column = (RAY_PITCH_ANGLE / 8.0).to_radians();
    // A place in the box: columns across from its left edge, points down from its top.
    type Place = (f32, f32);
    // How far a quarter-round has come down, `across` of the way from its low end to its
    // high one.
    let round = |across: f32| STRIP_ROUND * (1.0 - across * across).max(0.0).sqrt();
    // The round end of the strip in `column`, which begins `from` down: from its high end at
    // the column's right to its low end at its left.
    let end = |column: usize, from: f32| -> Vec<Place> {
        (0..=STEPS)
            .map(|step| {
                let across = (std::f32::consts::FRAC_PI_2 * step as f32 / STEPS as f32).cos();
                (column as f32 - 1.0 + across, from + round(across))
            })
            .collect()
    };
    let back = |mut places: Vec<Place>| {
        places.reverse();
        places
    };
    // A strip: the stretches it fills, each a column with where it begins and ends at the
    // column's left edge plus what a quarter-round adds, and the lines round it. A foot
    // tapers to nothing where its round meets the face's edge, and a line turned back on
    // itself there would be drawn with a spike: the lines end at that point instead.
    // An edge of a stretch: how far down it is at the column's left, and whether a
    // quarter-round is added to that.
    type Edge = (f32, bool);
    struct Strip {
        fills: Vec<(usize, Edge, Edge)>,
        lines: Vec<Vec<Place>>,
    }
    let mut pieces: [Vec<Strip>; 2] = [Vec::new(), Vec::new()];
    for (index, from) in STRIP_ENDS.into_iter().enumerate() {
        let column = index + 1;
        let mut outline = vec![(column as f32 - 1.0, 0.0), (column as f32, 0.0)];
        outline.extend(end(column, from));
        outline.push(outline[0]);
        pieces[0].push(Strip {
            fills: vec![(column, (0.0, false), (from, true))],
            lines: vec![outline],
        });
    }
    for column in [2, 3] {
        let from = STRIP_ENDS[column - 1];
        let mut outline = back(end(column - 1, foot));
        outline.extend(back(end(column, from)));
        outline.extend(end(column, foot));
        let under = vec![(column as f32 - 1.0, tall), (column as f32 - 2.0, tall)];
        pieces[1].push(Strip {
            fills: vec![
                (column, (from, true), (foot, true)),
                (column - 1, (foot, true), (tall, false)),
            ],
            lines: vec![outline, under],
        });
    }
    let mut outline = back(end(3, foot));
    outline.extend([(3.0, 0.0), (4.0, 0.0), (4.0, tall)]);
    pieces[1].push(Strip {
        fills: vec![(4, (0.0, false), (tall, false)), (3, (foot, true), (tall, false))],
        lines: vec![outline, vec![(4.0, tall), (2.0, tall)]],
    });

    for half in [0.0, std::f32::consts::PI] {
        for (piece, home) in pieces.iter().zip([half - turn, half + turn]) {
            let at = |(across, down): Place| {
                on_circle(centre, MEDAL_RADIUS - down, home + (across - 2.0) * column)
            };
            for strip in piece {
                let mut mesh = egui::Mesh::default();
                for &(column, top, bottom) in &strip.fills {
                    let base = mesh.vertices.len() as u32;
                    for step in 0..=STEPS {
                        let across = step as f32 / STEPS as f32;
                        for (from, rounded) in [top, bottom] {
                            let down = from + if rounded { round(across) } else { 0.0 };
                            let point = at((column as f32 - 1.0 + across, down));
                            mesh.colored_vertex(point, fill(point));
                        }
                    }
                    for step in 0..STEPS as u32 {
                        let corner = base + 2 * step;
                        mesh.add_triangle(corner, corner + 1, corner + 3);
                        mesh.add_triangle(corner, corner + 3, corner + 2);
                    }
                }
                shapes.push(Shape::mesh(mesh));
                for line in &strip.lines {
                    shapes.push(Shape::line(
                        line.iter().copied().map(at).collect(),
                        Stroke::new(STRIP_LINE, edge),
                    ));
                }
            }
        }
    }
}

/// A flat ring between two radii round `centre`, feathered a pixel at both edges.
fn ring(centre: Pos2, outer: f32, inner: f32, colour: Color32, pixel: f32) -> Shape {
    const STEPS: u32 = 128;
    let soft = pixel / 2.0;
    let rows = [
        (outer + soft, Color32::TRANSPARENT),
        (outer - soft, colour),
        (inner + soft, colour),
        (inner - soft, Color32::TRANSPARENT),
    ];
    let mut mesh = egui::Mesh::default();
    for (radius, colour) in rows {
        for step in 0..STEPS {
            let angle = std::f32::consts::TAU * step as f32 / STEPS as f32;
            mesh.colored_vertex(on_circle(centre, radius, angle), colour);
        }
    }
    for band in 0..rows.len() as u32 - 1 {
        for step in 0..STEPS {
            let next = (step + 1) % STEPS;
            let (a, b) = (band * STEPS + step, band * STEPS + next);
            let (c, d) = (a + STEPS, b + STEPS);
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Shape::mesh(mesh)
}

/// The label set out for the medallion's face, a circle `room` in radius: in one to three
/// centred lines, at the largest of [`MEDAL_TEXT`] at which every line lies inside the face,
/// in as few lines as that takes. Returns the lines and the size. A label that fits at no
/// size is set at the smallest, in the lines that overrun least.
fn medal_caption(ui: &egui::Ui, caps: &str, room: f32) -> (String, f32) {
    let words: Vec<&str> = caps.split(' ').filter(|word| !word.is_empty()).collect();
    let mut settings: Vec<Vec<String>> = vec![vec![words.join(" ")]];
    for first in 1..words.len() {
        settings.push(vec![words[..first].join(" "), words[first..].join(" ")]);
        for second in first + 1..words.len() {
            settings.push(vec![
                words[..first].join(" "),
                words[first..second].join(" "),
                words[second..].join(" "),
            ]);
        }
    }
    // How much room the tightest line of a setting has to spare at `size`: each line against
    // the chord of the face at its own height.
    let spare = |lines: &[String], size: f32| {
        let height = plaque_label(ui, "X", Color32::WHITE, size).size().y;
        let top = -height * lines.len() as f32 / 2.0;
        lines
            .iter()
            .enumerate()
            .map(|(row, line)| {
                let from = top + height * row as f32;
                let far = from.abs().max((from + height).abs());
                let chord = 2.0 * (room * room - far * far).max(0.0).sqrt();
                chord - plaque_label(ui, line, Color32::WHITE, size).size().x
            })
            .fold(f32::INFINITY, f32::min)
    };
    let best = |size: f32, count: Option<usize>| {
        settings
            .iter()
            .filter(|lines| count.is_none_or(|count| lines.len() == count))
            .map(|lines| (spare(lines, size), lines))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    for size in MEDAL_TEXT {
        for count in 1..=3 {
            if let Some((spare, lines)) = best(size, Some(count))
                && spare >= 0.0
            {
                return (lines.join("\n"), size);
            }
        }
    }
    let smallest = MEDAL_TEXT[MEDAL_TEXT.len() - 1];
    let lines = best(smallest, None).map_or_else(|| caps.to_owned(), |(_, lines)| lines.join("\n"));
    (lines, smallest)
}

/// The medallion's own part of the tracery (see [`ray_tracery_on`]), round `centre`: as its
/// frames turn into line, their marks - the rays' outlines - and their two pieces light in the
/// tracery's gold, and stay lit while the game is on. Drawn at full strength though the
/// medallion itself is dimmed then.
fn medal_tracery(ui: &egui::Ui, centre: Pos2) {
    let Some((_, shown, _)) = tracery_now(ui.ctx()) else {
        return;
    };
    let aligned = medal_aligned(ui.ctx());
    let painter = ui
        .ctx()
        .layer_painter(ui.layer_id())
        .with_clip_rect(ui.clip_rect());
    let strength = shown.clamp(0.0, 1.0) * aligned;
    let mark = Stroke::new(
        TRACERY_EDGE_LINE,
        theme::GOLD_BRIGHT.gamma_multiply(TRACERY_ALPHA * strength),
    );
    let turn = (MEDAL_REST_TURN * (1.0 - aligned)).to_radians();
    for (outer, turn) in medal_frames(turn) {
        for angle in medal_marks(turn) {
            painter.line_segment(medal_mark(centre, outer, angle), mark);
        }
    }
    let bright = theme::GOLD_BRIGHT.gamma_multiply(strength);
    let mut strips = Vec::new();
    medal_strips(
        &mut strips,
        centre,
        turn,
        &|_| bright,
        Color32::from_black_alpha((215.0 * strength) as u8),
    );
    painter.extend(strips);
    if aligned > 0.0 && aligned < 1.0 {
        ui.ctx().request_repaint();
    }
}

// ── The rays ─────────────────────────────────────────────────────────────────

/// How many rays leave the medallion either side of straight up, and the angle from one to the
/// next: all the way round. The first stands half that angle off straight up.
const RAYS_A_SIDE: usize = 10;
const RAY_PITCH_ANGLE: f32 = 18.0;
/// How strongly a ray shows at the button's centre, and the share of that left where it is
/// [`RAY_REACH`] from it. Between the faint field the rays were (4.5%, falling to 45% of that)
/// and a mock-up's (55% gold, falling to a fifth), owner, 2026-12-05: strong at the button,
/// weakening as it spreads - halfway, then a quarter weaker than that.
const RAY_ALPHA: f32 = 0.225;
const RAY_REACH: f32 = 560.0;
const RAY_FAR: f32 = 0.22;
/// Something that reaches within this of both sides of the panel is a wall: the field ends
/// at it.
const RAY_WALL: f32 = 60.0;
/// The room a line of text keeps to its left and right, where it has no edge of its own.
const RAY_TEXT_ROOM: f32 = 4.0;

/// A simple shape a ray stops at.
#[derive(Clone, Copy)]
enum RayPiece {
    Box(Rect),
    Disc(Pos2, f32),
}

/// Something on the card the rays stop at, in the shape it is drawn in: a ray ends at its
/// edge, not at the rectangle it was laid out in (owner, 2026-11-30).
#[derive(Clone)]
pub struct RayBlock {
    /// The box all of it lies in.
    bounds: Rect,
    pieces: Vec<RayPiece>,
}

impl RayBlock {
    /// A plain rectangle.
    pub fn rect(rect: Rect) -> Self {
        Self {
            bounds: rect,
            pieces: vec![RayPiece::Box(rect)],
        }
    }

    /// A line of text: its box, with a little room either side.
    pub fn text(rect: Rect) -> Self {
        Self::rect(rect.expand2(vec2(RAY_TEXT_ROOM, 0.0)))
    }

    /// A disc.
    pub fn disc(centre: Pos2, radius: f32) -> Self {
        Self {
            bounds: Rect::from_center_size(centre, egui::Vec2::splat(2.0 * radius)),
            pieces: vec![RayPiece::Disc(centre, radius)],
        }
    }

    /// A rectangle with its corners rounded to `radii`, clockwise from the top left.
    pub fn rounded(rect: Rect, radii: [f32; 4]) -> Self {
        let [top_left, top_right, bottom_right, bottom_left] = radii;
        // How far in the straight middle starts, from each side.
        let (left, right) = (top_left.max(bottom_left), top_right.max(bottom_right));
        let (top, bottom) = (top_left.max(top_right), bottom_left.max(bottom_right));
        let mut pieces = vec![
            RayPiece::Box(Rect::from_min_max(
                pos2(rect.left() + left, rect.top()),
                pos2(rect.right() - right, rect.bottom()),
            )),
            RayPiece::Box(Rect::from_min_max(
                pos2(rect.left(), rect.top() + top),
                pos2(rect.right(), rect.bottom() - bottom),
            )),
        ];
        // Each corner: its disc, and what of its square the disc's own square leaves.
        for (corner, radius, inward) in [
            (rect.left_top(), top_left, vec2(left, top)),
            (rect.right_top(), top_right, vec2(-right, top)),
            (rect.right_bottom(), bottom_right, vec2(-right, -bottom)),
            (rect.left_bottom(), bottom_left, vec2(left, -bottom)),
        ] {
            let inner = corner + inward;
            let centre = corner + vec2(inward.x.signum(), inward.y.signum()) * radius;
            if radius > 0.0 {
                pieces.push(RayPiece::Disc(centre, radius));
            }
            for filler in [
                Rect::from_two_pos(pos2(centre.x, corner.y), inner),
                Rect::from_two_pos(pos2(corner.x, centre.y), inner),
            ] {
                if filler.width() > 0.01 && filler.height() > 0.01 {
                    pieces.push(RayPiece::Box(filler));
                }
            }
        }
        Self {
            bounds: rect,
            pieces,
        }
    }

    /// This and `other`, as one thing.
    #[must_use]
    pub fn with(mut self, other: Self) -> Self {
        self.bounds = self.bounds.union(other.bounds);
        self.pieces.extend(other.pieces);
        self
    }

    /// The stretches of a ray from `from`, going `towards` (a unit vector), that lie inside
    /// each of its pieces: where it enters and where it leaves, as distances along the ray.
    fn crossings(&self, from: Pos2, towards: egui::Vec2) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.pieces.iter().filter_map(move |piece| {
            let (enters, leaves) = match *piece {
                RayPiece::Box(rect) => {
                    // The stretch of the ray inside the box's width, or its height.
                    let span = |from: f32, by: f32, low: f32, high: f32| {
                        if by.abs() < 1e-6 {
                            if from > low && from < high {
                                (f32::NEG_INFINITY, f32::INFINITY)
                            } else {
                                (f32::INFINITY, f32::NEG_INFINITY)
                            }
                        } else {
                            let (a, b) = ((low - from) / by, (high - from) / by);
                            (a.min(b), a.max(b))
                        }
                    };
                    let across = span(from.x, towards.x, rect.left(), rect.right());
                    let down = span(from.y, towards.y, rect.top(), rect.bottom());
                    (across.0.max(down.0), across.1.min(down.1))
                }
                RayPiece::Disc(centre, radius) => {
                    let to = centre - from;
                    let along = to.dot(towards);
                    let half_chord_sq = radius * radius - (to.length_sq() - along * along);
                    if half_chord_sq <= 0.0 {
                        return None;
                    }
                    (along - half_chord_sq.sqrt(), along + half_chord_sq.sqrt())
                }
            };
            (leaves > enters.max(0.0)).then_some((enters.max(0.0), leaves))
        })
    }

    /// How far from `from`, going `towards`, a ray meets it, if it does.
    fn met(&self, from: Pos2, towards: egui::Vec2) -> Option<f32> {
        self.crossings(from, towards)
            .map(|(enters, _)| enters)
            .min_by(f32::total_cmp)
    }

    /// How far from `from`, a point inside it, a ray going `towards` leaves it.
    fn left(&self, from: Pos2, towards: egui::Vec2) -> f32 {
        self.crossings(from, towards)
            .map(|(_, leaves)| leaves)
            .fold(0.0, f32::max)
    }
}

/// What the rays stop at this frame, noted while the card they are on is being laid out.
#[derive(Clone, Default)]
struct RayBlocks {
    /// The layer the card is on, while it is being laid out: a tooltip or an open dropdown
    /// over the card is not on it.
    layer: Option<egui::LayerId>,
    blocks: Vec<RayBlock>,
}

fn blocks_id() -> egui::Id {
    egui::Id::new("civ5vp-ray-blocks")
}

/// Something the rays stop at, in its own shape. Heeded only on the card the rays are on,
/// while it is being laid out; the boxes, cards and checks drawn here say theirs themselves.
pub fn ray_block(ui: &egui::Ui, block: RayBlock) {
    if block.bounds.width() < 1.0 || block.bounds.height() < 1.0 {
        return;
    }
    let layer = ui.layer_id();
    ui.ctx().data_mut(|data| {
        let noted = data.get_temp_mut_or_default::<RayBlocks>(blocks_id());
        if noted.layer == Some(layer) {
            noted.blocks.push(block);
        }
    });
}

/// What `contents` draws, as one rectangle the rays stop at.
pub fn blocking_rays<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let scope = ui.scope(contents);
    ray_block(ui, RayBlock::rect(scope.response.rect));
    scope.inner
}

/// A line of text the rays stop at.
pub trait BlocksRays {
    fn blocks_rays(self, ui: &egui::Ui) -> Self;
}

impl BlocksRays for egui::Response {
    fn blocks_rays(self, ui: &egui::Ui) -> Self {
        ray_block(ui, RayBlock::text(self.rect));
        self
    }
}

/// The rays of the card (owner, 2026-11-30, after the sunburst over the door of the Eastern
/// Columbia Building): gold rays from the very centre of the main button, behind it, all the
/// way round, each as wide as the gap to the next - so at the panel's rim, where they end, gold
/// and navy are one to one.
///
/// A ray stops at what it meets on the card - a button, a round emblem, a line of text - as
/// light does: flat against the thing's own edge, round where the thing is round, and what
/// lies behind it from the button is in its shadow. A ray half met goes on half as wide.
///
/// Reserved before the card's contents, so it lies under them; painted once they are laid out.
#[must_use = "rays never painted leave nothing on the card"]
pub struct RayField(
    egui::layers::ShapeIdx,
    egui::layers::ShapeIdx,
    /// Over the rays and their tracery, under the card's contents: the panel's corner fans.
    egui::layers::ShapeIdx,
    /// Over those, still under the card's contents: the chosen choices' rays.
    egui::layers::ShapeIdx,
);

/// Reserve the rays' place under what `ui` holds next, and start noting what they stop at.
pub fn ray_field(ui: &egui::Ui) -> RayField {
    // While there are no rays - the game off, and none running back - nothing is noted, and
    // `paint` works nothing out: the rays' geometry was a sixth of every frame for a picture
    // that was not drawn (2026-12-01).
    let layer = tracery_now(ui.ctx()).map(|_| ui.layer_id());
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            blocks_id(),
            RayBlocks {
                layer,
                blocks: Vec::new(),
            },
        );
    });
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            chosen_rays_id(),
            ChosenRays {
                layer: Some(ui.layer_id()),
                rays: Vec::new(),
            },
        );
    });
    RayField(
        ui.painter().add(Shape::Noop),
        ui.painter().add(Shape::Noop),
        ui.painter().add(Shape::Noop),
        ui.painter().add(Shape::Noop),
    )
}

impl RayField {
    /// Paint the rays, from the medallion laid out this frame to what was noted since
    /// [`ray_field`]. `ui` is the panel's, with all its contents laid out.
    pub fn paint(self, ui: &egui::Ui) {
        let chosen = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<ChosenRays>(chosen_rays_id()))
            .unwrap_or_default()
            .rays;
        ui.painter().set(self.3, chosen_ray_mesh(&chosen, pixel_of(ui)));
        let blocks = ui
            .ctx()
            .data_mut(|data| data.remove_temp::<RayBlocks>(blocks_id()))
            .unwrap_or_default()
            .blocks;
        // No rays while the game is off (owner, 2026-11-30), and so nothing to work out.
        if tracery_now(ui.ctx()).is_none() {
            return;
        }
        let drawn: Option<PlaqueDrawn> = ui.ctx().data(|data| data.get_temp(plaque_id()));
        let Some(PlaqueDrawn {
            rect: plaque,
            within,
            ..
        }) = drawn
        else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let reach = f32::from(PANEL_PADDING) - RIM;
        // The panel inside its rim.
        let mut bounds = Rect::from_min_max(
            pos2(ui.max_rect().left() - reach, ui.max_rect().top() - reach),
            pos2(ui.max_rect().right() + reach, ui.min_rect().bottom() + reach),
        )
        .round_to_pixels(ppp);
        let origin = plaque.center();
        // A wall across the panel ends the field.
        let (left, right) = (bounds.left() + RAY_WALL, bounds.right() - RAY_WALL);
        for wall in blocks
            .iter()
            .map(|block| block.bounds)
            .filter(|rect| rect.left() < left && rect.right() > right)
        {
            if wall.center().y > origin.y {
                bounds.max.y = bounds.max.y.min(wall.top());
            } else {
                bounds.min.y = bounds.min.y.max(wall.bottom());
            }
        }
        if !bounds.is_positive() || !bounds.contains(origin) {
            return;
        }
        let blocks: Vec<RayBlock> = blocks
            .into_iter()
            .filter(|block| block.bounds.intersects(bounds) && !block.bounds.contains(origin))
            .collect();
        // Always the same tone (owner, 2026-11-30): while the game is on, when the button is
        // dimmed, and while they run back after it has closed and the button is lit again -
        // not brighter under the pointer. Halfway from the quiet tone to gold (2026-12-05).
        let strength = RAY_ALPHA;
        let colour = theme::QUIET_TOP.lerp_to_gamma(theme::GOLD, 0.5);
        // No rays while the game is off (owner, 2026-11-30): they grow out of the button
        // with the lines along their edges when Play starts the game, so the whole show is a
        // surprise, and run back into it with them when the game closes.
        // From the inner frame's inner edge, once the frames are in line (owner, 2026-12-06:
        // not from the middle, over the picture and the label): how far out from the centre
        // they have come.
        let grown = tracery_now(ui.ctx()).map_or(0.0, |(since_on, _, _)| {
            let since = since_on - MEDAL_TURN_TIME;
            if since > 0.0 {
                medal_face() + since * TRACERY_EDGE_SPEED
            } else {
                0.0
            }
        });
        let mut reach = ui
            .ctx()
            .data(|data| data.get_temp::<RayReach>(ray_reach_id()))
            .unwrap_or_default();
        reach.begin(ui.ctx().cumulative_frame_nr(), ui.ctx().input(|input| input.time));
        let (mesh, rays) = ray_mesh(
            origin,
            &RayBlock::disc(origin, MEDAL_RADIUS),
            bounds,
            &blocks,
            colour.gamma_multiply(strength),
            1.0 / ppp,
            grown,
            &mut reach,
        );
        if reach.growing {
            ui.ctx().request_repaint();
        }
        ui.ctx()
            .data_mut(|data| data.insert_temp(ray_reach_id(), reach));
        let painter = ui.painter().with_clip_rect(bounds.intersect(ui.clip_rect()));
        painter.set(self.0, Shape::mesh(mesh));
        // The panel puts its fans over them, once it knows where it ends.
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                over_rays_id(),
                OverRays {
                    layer: ui.layer_id(),
                    slot: self.2,
                },
            );
        });

        // The tracery, while the game is on. The edges are drawn first, out from the button's
        // centre all at one speed, so the longest sets when the rest begins: said for the
        // medallion's part of it too.
        let longest = rays
            .iter()
            .flat_map(|ray| [ray.edges.first(), ray.edges.last()])
            .flatten()
            .map(|(_, clear)| *clear)
            .fold(0.0, f32::max);
        // On the tracery's clock, which runs from the inner frame's inner edge: the edges are
        // there as soon as the frames are in line.
        let inside_from = (longest - medal_face()).max(0.0) / TRACERY_EDGE_SPEED + TRACERY_PAUSE;
        // No later than this is all of it drawn: the frames' turn, the edges, and the longest
        // way out with room for its last chevron. Only for a tracery never seen whole.
        let whole_by = MEDAL_TURN_TIME
            + inside_from
            + (bounds.size().length() + TRACERY_LAST_CHEVRON) / TRACERY_SPEED;
        ui.ctx().data_mut(|data| {
            let tracery = data.get_temp_mut_or_default::<Tracery>(tracery_id());
            tracery.inside_from = inside_from;
            tracery.whole_by = whole_by;
        });
        if let Some((since_on, shown, _)) = tracery_now(ui.ctx()) {
            // Once the medallion's frames have turned into line and their pieces have met - on
            // a clock that has the lines start at the inner frame's inner edge, where the rays
            // start.
            let elapsed = since_on - MEDAL_TURN_TIME + medal_face() / TRACERY_EDGE_SPEED;
            let (lines, drawn) = ray_tracery(origin, &rays, elapsed, shown, inside_from);
            painter.set(self.1, Shape::Vec(lines));
            // Inside the medallion the same lines on the same rays, and under them the rays'
            // fill: from the inner frame's inner edge out across both frames, where they go on
            // as the rays outside - one gradient, one pattern. The face, its picture and its
            // label, stay clear of them (owner, 2026-12-06; from the very middle before).
            let mut drawn_within = true;
            if let Some(slot) = within {
                let inward: Vec<RayDrawn> = rays
                    .iter()
                    .map(|ray| RayDrawn {
                        from: ray.from,
                        to: ray.to,
                        leaves: vec![medal_face(); ray.leaves.len()],
                        edges: vec![(medal_face(), MEDAL_RADIUS); ray.leaves.len()],
                    })
                    .collect();
                let (lines, all) = ray_tracery(origin, &inward, elapsed, shown, inside_from);
                let fill = colour.gamma_multiply(strength);
                let within_fill = ray_fill_within(origin, &inward, grown, fill, 1.0 / ppp);
                let mut shapes = vec![Shape::mesh(within_fill)];
                shapes.extend(lines);
                ui.painter().set(slot, Shape::Vec(shapes));
                drawn_within = all;
            }
            let whole = drawn && drawn_within;
            let running_back = ui.ctx().data_mut(|data| {
                let tracery = data.get_temp_mut_or_default::<Tracery>(tracery_id());
                // The first moment all of it stood: where its running back begins.
                if whole && tracery.on && tracery.whole_at.is_none() {
                    tracery.whole_at = Some(since_on);
                }
                !tracery.on
            });
            if !whole || running_back || shown < 1.0 {
                ui.ctx().request_repaint();
            }
        }
    }
}

// ── The tracery ──────────────────────────────────────────────────────────────

/// How fast the lines along the rays' edges run out from the button, in points a second, and
/// how fast the lines inside the rays are drawn after them.
const TRACERY_SPEED: f32 = 370.0;
/// The edges at the insides' speed (owner, 2026-11-30; they ran at 1300).
const TRACERY_EDGE_SPEED: f32 = TRACERY_SPEED;
/// The pause between the edges being drawn and the insides beginning.
const TRACERY_PAUSE: f32 = 0.12;
/// How much longer than the way out to the panel's far corner the last chevron may take: its
/// arm, its run back and its arch.
const TRACERY_LAST_CHEVRON: f32 = 150.0;
/// How far from the button's centre the first chevron's point stands, how much further each
/// next one is than the one before, and the least it is further: the same on every ray, so the
/// chevrons stand in rings.
const TRACERY_FIRST: f32 = 24.0;
const TRACERY_GROWTH: f32 = 1.09;
const TRACERY_LEAST_STEP: f32 = 7.0;
/// How far out a ray is wide enough for the whole pattern. Nearer, where it is a few pixels
/// across, a chevron's arms run straight to the ray's edges, with no halfway line and no arch.
const TRACERY_WHOLE_FROM: f32 = 70.0;
/// The angle a chevron's arms make with the ray's middle, in degrees.
const TRACERY_SWEEP: f32 = 35.0;
/// How far an arch reaches outward, as a share of the way to the next arch.
const TRACERY_ARCH: f32 = 0.8;
/// The lines: their width, and how strongly their gold shows.
/// The lines along a ray's edges, and the lines within it: the edges twice the first drawing's
/// 1 px and the insides half of it (owner, 2026-11-30), a frame round finer leading.
const TRACERY_EDGE_LINE: f32 = 2.0;
const TRACERY_INNER_LINE: f32 = 0.5;
const TRACERY_ALPHA: f32 = 0.62;

/// Whether the tracery is on, and since when.
#[derive(Clone, Copy, Default)]
struct Tracery {
    on: bool,
    since: f64,
    /// How long after it comes on the lines inside the rays begin: once the lines along the
    /// rays' edges have run out, as the last frame found them.
    inside_from: f32,
    /// How long after coming on all of it was first seen drawn, this time on; and no later
    /// than when it must be, as the last frame worked it out.
    whole_at: Option<f32>,
    whole_by: f32,
    /// While it runs back, the game closed: how far into its drawing it was when that began.
    back_from: f32,
}

fn tracery_id() -> egui::Id {
    egui::Id::new("civ5vp-ray-tracery")
}

/// Say whether the game is on. From the moment it is, gold lines are drawn over the card's
/// rays (owner, 2026-11-30, after an Art Deco skylight's leading): first a line along each
/// edge of each ray, out from the button, all at one speed; when they have arrived, a line up
/// the middle of each ray, and as it passes each ring two arms sweep back from it to halfway
/// to the ray's edges and run back along that halfway line to the arms before, a quarter
/// arch springing from each arm's turn, out and over to meet the ray's edge square on. The tracery stays while the game is on.
/// When the game is closed all of it is played in reverse (owner, 2026-11-30), at the speed it
/// was drawn: the insides run back to the middle lines and those into the button, then the
/// edges, and last the medallion's frames turn back out of line.
pub fn ray_tracery_on(ctx: &egui::Context, on: bool) {
    let now = ctx.input(|input| input.time);
    ctx.data_mut(|data| {
        let tracery = data.get_temp_mut_or_default::<Tracery>(tracery_id());
        if tracery.on == on {
            return;
        }
        // How far into its drawing it stands: while on, as long as it has been; while running
        // back, what is left of that.
        let since = (now - tracery.since) as f32;
        let stands = if tracery.since <= 0.0 {
            0.0
        } else if tracery.on {
            since
        } else {
            (tracery.back_from - since).max(0.0)
        };
        if on {
            // Drawn on from where it stands: a game started again while the last one's tracery
            // is still running back.
            tracery.since = (now - f64::from(stands)).max(1e-6);
            tracery.whole_at = None;
        } else {
            // Back from where it stands, and no further out than where all of it is drawn -
            // past that nothing more was drawn, so nothing would be seen to move.
            tracery.back_from = stands.min(tracery.whole_at.unwrap_or(tracery.whole_by));
            // Never on before: nothing to run back.
            tracery.since = if tracery.since > 0.0 { now.max(1e-6) } else { 0.0 };
        }
        tracery.on = on;
    });
}

/// How far into its drawing the tracery stands, in seconds - as long as it has been on, or,
/// once the game is closed, running back from there to nothing - how much of its strength it
/// shows, and how long after coming on its insides begin. Nothing while there is no tracery.
fn tracery_now(ctx: &egui::Context) -> Option<(f32, f32, f32)> {
    let now = ctx.input(|input| input.time);
    let tracery: Tracery = ctx.data(|data| data.get_temp(tracery_id()))?;
    if tracery.since <= 0.0 {
        return None;
    }
    let since = (now - tracery.since) as f32;
    let elapsed = if tracery.on {
        since
    } else {
        tracery.back_from - since
    };
    (elapsed > 0.0).then_some((elapsed, 1.0, tracery.inside_from))
}

/// How far into its drawing the tracery stands, in seconds; nothing while there is none. For
/// the tests, which cannot see a line being drawn.
pub fn tracery_stands(ctx: &egui::Context) -> Option<f32> {
    tracery_now(ctx).map(|(elapsed, _, _)| elapsed)
}

/// One ray as it was drawn: the angles of its two edges, and across it, at even steps, where
/// a line from the button's centre leaves the button and how far it is clear.
struct RayDrawn {
    from: f32,
    to: f32,
    /// Where each line leaves the button.
    leaves: Vec<f32>,
    /// The stretch of each line the tracery is drawn on: from the button's edge as far as it
    /// is clear - or, inside the button, from its label to its edge.
    edges: Vec<(f32, f32)>,
}

impl RayDrawn {
    /// The stretch of the line at `angle` the tracery is drawn on.
    fn span(&self, angle: f32) -> (f32, f32) {
        let last = self.edges.len().saturating_sub(1);
        let at = ((angle - self.from) / (self.to - self.from)).clamp(0.0, 1.0) * last as f32;
        self.edges
            .get(at.round() as usize)
            .copied()
            .unwrap_or((0.0, 0.0))
    }
}

/// The tracery over `rays`, `elapsed` seconds after the game came on, at `shown` of its
/// strength, its insides beginning `inside_from` seconds in; and whether all of it is drawn
/// yet. Every line runs out from the button's centre (owner, 2026-12-05), and is drawn on a
/// ray's stretch once it has come that far: inside the button and outside it, the same lines
/// on the same rings, so the pattern runs unbroken through the button's edge.
fn ray_tracery(
    origin: Pos2,
    rays: &[RayDrawn],
    elapsed: f32,
    shown: f32,
    inside_from: f32,
) -> (Vec<Shape>, bool) {
    let speed = TRACERY_SPEED;
    let colour = theme::GOLD_BRIGHT.gamma_multiply(TRACERY_ALPHA * shown);
    // The pen in hand: the edges' first, then the insides'.
    let pen = std::cell::Cell::new(Stroke::new(TRACERY_EDGE_LINE, colour));
    let direction = |angle: f32| vec2(angle.sin(), -angle.cos());
    let mut shapes = Vec::new();
    let mut drawn = true;
    // A line through `points` - each an angle and a distance from the button's centre - as
    // much of it as `length` reaches, and only on the ray's stretch.
    let mut line = |ray: &RayDrawn, points: &[(f32, f32)], length: f32| {
        if length <= 0.0 {
            drawn = false;
            return;
        }
        let mut run: Vec<Pos2> = Vec::new();
        let mut left = length;
        let mut flush = |run: &mut Vec<Pos2>| {
            if run.len() > 1 {
                shapes.push(Shape::line(std::mem::take(run), pen.get()));
            }
            run.clear();
        };
        // In short steps, so that it stops at a shadow's edge, not a corner past it.
        let fine: Vec<(f32, f32)> = points
            .windows(2)
            .flat_map(|pair| {
                (0..6).map(move |step| {
                    let t = step as f32 / 6.0;
                    (
                        pair[0].0 + (pair[1].0 - pair[0].0) * t,
                        pair[0].1 + (pair[1].1 - pair[0].1) * t,
                    )
                })
            })
            .chain(points.last().copied())
            .collect();
        let mut before: Option<Pos2> = None;
        for (angle, distance) in fine {
            let (near, far) = ray.span(angle);
            let mut at = origin + direction(angle) * distance;
            if let Some(before) = before {
                let step = (at - before).length();
                if step > left {
                    at = before + (at - before) * (left / step.max(1e-6));
                    drawn = false;
                }
                left -= step;
            }
            if distance < near - 0.5 || distance > far + 0.5 {
                flush(&mut run);
            } else {
                run.push(at);
            }
            before = Some(at);
            if left <= 0.0 {
                break;
            }
        }
        flush(&mut run);
    };

    let inside = (elapsed - inside_from) * speed;
    // The edges first, all at one speed, from the centre.
    for ray in rays {
        for angle in [ray.from, ray.to] {
            let (near, far) = ray.span(angle);
            line(ray, &[(angle, near), (angle, far)], elapsed * TRACERY_EDGE_SPEED - near);
        }
    }
    if inside <= 0.0 {
        return (shapes, false);
    }
    pen.set(Stroke::new(TRACERY_INNER_LINE, colour));
    let half = RAY_PITCH_ANGLE.to_radians() / 4.0;
    let sweep = TRACERY_SWEEP.to_radians().tan();
    // How much further out a chevron's point is than where its arms end: at the halfway line,
    // and at the ray's edge.
    let to_halfway = 1.0 + (half / 2.0).tan() / sweep;
    let to_edge = 1.0 + half.tan() / sweep;
    for ray in rays {
        let middle = (ray.from + ray.to) / 2.0;
        let (near, far) = ray.span(middle);
        // The middle line, and the chevron at each ring it has passed.
        line(ray, &[(middle, near), (middle, far)], inside - near);
        let mut point = TRACERY_FIRST;
        // Where the arms before this chevron's turned: this one's run back to there.
        let mut turned_before: Option<f32> = None;
        // Every ring whose chevron reaches onto this stretch: its arms end nearer the button
        // than its point, its arch further out.
        while point / to_edge < far {
            let next = point + (point * (TRACERY_GROWTH - 1.0)).max(TRACERY_LEAST_STEP);
            // How much of this chevron is drawn: from when the middle line reaches its point.
            let reached = inside - point;
            if next <= near {
                // Nearer than this stretch; the next chevron's arms still run back to it.
                turned_before = (point >= TRACERY_WHOLE_FROM).then_some(point / to_halfway);
            } else if point < TRACERY_WHOLE_FROM {
                for way in [-1.0_f32, 1.0] {
                    line(
                        ray,
                        &[(middle, point), (middle + way * half, point / to_edge)],
                        reached,
                    );
                }
                turned_before = None;
            } else {
                let turn = point / to_halfway;
                for way in [-1.0_f32, 1.0] {
                    let halfway = middle + way * half / 2.0;
                    let back = turned_before.unwrap_or(turn);
                    line(ray, &[(middle, point), (halfway, turn), (halfway, back)], reached);
                    // The arch, from the arm's turn out and over to the ray's edge: a quarter
                    // of a round, which leaves along the halfway line and meets the edge
                    // square on, at its height.
                    let arm = (origin + direction(middle) * point
                        - (origin + direction(halfway) * turn))
                        .length();
                    let height = TRACERY_ARCH * (next - point) / to_halfway;
                    let arch: Vec<(f32, f32)> = (0..=8)
                        .map(|step| {
                            let around = std::f32::consts::FRAC_PI_2 * step as f32 / 8.0;
                            (
                                halfway + way * half / 2.0 * (1.0 - around.cos()),
                                turn + height * around.sin(),
                            )
                        })
                        .collect();
                    line(ray, &arch, reached - arm);
                }
                turned_before = Some(turn);
            }
            point = next;
        }
    }
    (shapes, drawn)
}

/// Where a [`RayBlock`] lies as seen from the button's centre: the middle and the half-width
/// of the cone that holds it, as angles clockwise from straight up.
struct Shadow<'a> {
    block: &'a RayBlock,
    middle: f32,
    half: f32,
}

/// `angle` turned the short way round to within half a turn of nothing.
fn short_way(angle: f32) -> f32 {
    angle - (angle / std::f32::consts::TAU).round() * std::f32::consts::TAU
}

impl<'a> Shadow<'a> {
    fn of(block: &'a RayBlock, origin: Pos2) -> Self {
        let rect = block.bounds;
        let towards = rect.center() - origin;
        let middle = towards.x.atan2(-towards.y);
        // How far each corner stands off the middle.
        let (low, high) = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
        .iter()
        .map(|corner| {
            let out = *corner - origin;
            short_way(out.x.atan2(-out.y) - middle)
        })
        .fold((0.0_f32, 0.0_f32), |(low, high), off| (low.min(off), high.max(off)));
        Self {
            block,
            middle: middle + (low + high) / 2.0,
            half: (high - low) / 2.0,
        }
    }
}

/// How far each slice of each ray reached, frame to frame, so that a ray the page opens room
/// for grows into it rather than appearing there: the reach of every slice at the end of the
/// frame before, and of this frame's pass so far. A frame laid out in several passes grows
/// once, from the frame before, whatever its passes did in between.
#[derive(Clone, Default)]
struct RayReach {
    frame: u64,
    /// Per ray, each slice edge's angle and how far it reached, at the end of the frame before.
    before: Vec<Vec<(f32, f32)>>,
    before_at: f64,
    /// The same, for this pass.
    now: Vec<Vec<(f32, f32)>>,
    now_at: f64,
    /// Whether a slice is still growing toward room it has: then the frame after is drawn too.
    growing: bool,
}

fn ray_reach_id() -> egui::Id {
    egui::Id::new("civ5vp-ray-reach")
}

impl RayReach {
    /// Start a pass of `frame`, at `time`.
    fn begin(&mut self, frame: u64, time: f64) {
        if frame != self.frame {
            self.before = std::mem::take(&mut self.now);
            self.before_at = self.now_at;
            self.frame = frame;
        }
        self.now.clear();
        self.now_at = time;
        self.growing = false;
    }

    /// How far the slice of ray `ray` at `angle` reaches, with room out to `room`: all of it,
    /// if that is no further than it reached before - light stops at once at what comes in
    /// its way - or else as far as it has grown since, at the rays' speed. A ray never seen
    /// has all its room.
    fn limit(&mut self, ray: usize, angle: f32, room: f32) -> f32 {
        let Some(before) = self.before.get(ray).filter(|before| !before.is_empty()) else {
            return room;
        };
        let nearest = before.partition_point(|(at, _)| *at < angle);
        let was = [nearest.saturating_sub(1), nearest.min(before.len() - 1)]
            .into_iter()
            .map(|index| before[index])
            .min_by(|a, b| (a.0 - angle).abs().total_cmp(&(b.0 - angle).abs()))
            .map_or(room, |(_, reached)| reached);
        if room <= was {
            return room;
        }
        let grown = was + TRACERY_EDGE_SPEED * (self.now_at - self.before_at).max(0.0) as f32;
        if grown < room {
            self.growing = true;
        }
        grown.min(room)
    }

    /// Note how far the slice of ray `ray` at `angle` reached in this pass.
    fn note(&mut self, ray: usize, angle: f32, reached: f32) {
        if self.now.len() <= ray {
            self.now.resize_with(ray + 1, Vec::new);
        }
        self.now[ray].push((angle, reached));
    }
}

/// `colour` as a ray shows it `distance` from the button.
fn ray_tone(colour: Color32, distance: f32) -> Color32 {
    colour.linear_multiply(1.0 - (1.0 - RAY_FAR) * (distance / RAY_REACH).min(1.0))
}

/// The rays' fill inside the button: each of `rays` a band of the ring from the inner frame's
/// inner edge out to `reach`, no further than the button's outer rim - the face, its picture
/// and its label, clear of them - toned by distance from `origin` as the rays outside are, so
/// the two are one gradient, soft along its sides. `colour` is a ray at the centre.
fn ray_fill_within(
    origin: Pos2,
    rays: &[RayDrawn],
    reach: f32,
    colour: Color32,
    pixel: f32,
) -> egui::Mesh {
    const SLICES: usize = 12;
    let direction = |angle: f32| vec2(angle.sin(), -angle.cos());
    let clockwise = |angle: f32| vec2(angle.cos(), angle.sin());
    let mut mesh = egui::Mesh::default();
    let reach = reach.min(MEDAL_RADIUS);
    let face = medal_face();
    if colour.a() == 0 || reach <= face {
        return mesh;
    }
    let (inner, rim) = (ray_tone(colour, face), ray_tone(colour, reach));
    for ray in rays {
        // A band of the ring between the face's edge and how far they have come.
        let base = mesh.vertices.len() as u32;
        for k in 0..=SLICES {
            let at = ray.from + (ray.to - ray.from) * k as f32 / SLICES as f32;
            mesh.colored_vertex(origin + direction(at) * face, inner);
            mesh.colored_vertex(origin + direction(at) * reach, rim);
            if k > 0 {
                let (a, b) = (base + 2 * k as u32 - 2, base + 2 * k as u32);
                mesh.add_triangle(a, a + 1, b + 1);
                mesh.add_triangle(a, b + 1, b);
            }
        }
        let span = (face, reach);
        for (at, aside) in [(ray.from, -clockwise(ray.from)), (ray.to, clockwise(ray.to))] {
            ray_feather(&mut mesh, origin, direction(at), span, aside, colour, pixel);
        }
    }
    mesh
}

/// A soft edge for the rays: along `towards` from `origin`, from `near` to `far` out, `colour`
/// fading to nothing over `pixel` to the side `aside`.
fn ray_feather(
    mesh: &mut egui::Mesh,
    origin: Pos2,
    towards: egui::Vec2,
    (near, far): (f32, f32),
    aside: egui::Vec2,
    colour: Color32,
    pixel: f32,
) {
    // The tone changes its slope where the fade ends.
    let stops = [near, RAY_REACH.clamp(near, far), far];
    let base = mesh.vertices.len() as u32;
    for distance in stops {
        let at = origin + towards * distance;
        mesh.colored_vertex(at, ray_tone(colour, distance));
        mesh.colored_vertex(at + aside * pixel, Color32::TRANSPARENT);
    }
    for stop in 0..2 {
        let a = base + 2 * stop;
        mesh.add_triangle(a, a + 1, a + 3);
        mesh.add_triangle(a, a + 3, a + 2);
    }
}

/// How far it is from `origin`, inside `room`, to its edge along `towards`.
fn way_out(origin: Pos2, towards: egui::Vec2, room: Rect) -> f32 {
    let along = |at: f32, step: f32, low: f32, high: f32| {
        if step > 0.0 {
            (high - at) / step
        } else if step < 0.0 {
            (low - at) / step
        } else {
            f32::INFINITY
        }
    };
    along(origin.x, towards.x, room.left(), room.right())
        .min(along(origin.y, towards.y, room.top(), room.bottom()))
}

/// The rays from `origin` over `bounds`, each stopping where it meets one of `blocks`: every
/// ray a fan of thin slices on lines from `origin`, each slice from the edge of `sun` - the
/// button, which is see-through while it cannot be pressed, and shows no ray through it - as
/// far as its direction is clear, so a ray ends flat against the edge of what it meets. `colour` is a ray at the button; `pixel` is
/// a screen pixel, the width of the soft edge along a ray's sides and its shadows.
///
/// Worked out anew every frame - a few thousand slices - so the rays follow the layout in the
/// frame it changes, at any scale.
#[expect(
    clippy::too_many_arguments,
    reason = "the rays' geometry, their look, and how far they have grown, each its own"
)]
fn ray_mesh(
    origin: Pos2,
    sun: &RayBlock,
    bounds: Rect,
    blocks: &[RayBlock],
    colour: Color32,
    pixel: f32,
    grown: f32,
    reach: &mut RayReach,
) -> (egui::Mesh, Vec<RayDrawn>) {
    let pitch = RAY_PITCH_ANGLE.to_radians();
    let half = pitch / 4.0;
    let mut rays = Vec::with_capacity(2 * RAYS_A_SIDE);
    // Past every corner of the panel.
    let far = [
        bounds.left_top(),
        bounds.right_top(),
        bounds.right_bottom(),
        bounds.left_bottom(),
    ]
    .iter()
    .map(|corner| (*corner - origin).length())
    .fold(0.0, f32::max)
        + 2.0;
    // Slices no wider than a good half pixel at their far end.
    let slice = 0.6 * pixel / far;
    let shadows: Vec<Shadow<'_>> = blocks
        .iter()
        .map(|block| Shadow::of(block, origin))
        .collect();
    // Where the tracery's lines end: just past the panel's rim, so that it cuts them clean.
    let room = bounds.expand(TRACERY_EDGE_LINE);
    let direction = |angle: f32| vec2(angle.sin(), -angle.cos());
    // The way a direction turns as its angle grows: clockwise.
    let clockwise = |angle: f32| vec2(angle.cos(), angle.sin());
    let mut mesh = egui::Mesh::default();
    for index in 0..RAYS_A_SIDE {
        for side in [-1.0_f32, 1.0] {
            let angle = side * pitch * (index as f32 + 0.5);
            let (from, to) = (angle - half, angle + half);
            // The blocks any of this ray could meet.
            let near: Vec<&Shadow<'_>> = shadows
                .iter()
                .filter(|shadow| short_way(shadow.middle - angle).abs() <= shadow.half + half)
                .collect();
            // Thin even where nothing is in the way: a ray starts along the button's edge,
            // round its corners.
            let slices = ((to - from) / slice).ceil().max(1.0) as usize;
            // Each slice's edge: its angle, where it leaves the button, and how far it is
            // clear.
            let edges: Vec<(f32, f32, f32)> = (0..=slices)
                .map(|k| {
                    let at = from + (to - from) * k as f32 / slices as f32;
                    let leaves = sun.left(origin, direction(at));
                    let clear = near
                        .iter()
                        .filter_map(|shadow| shadow.block.met(origin, direction(at)))
                        .fold(far, f32::min)
                        .max(leaves);
                    (at, leaves, clear)
                })
                .collect();
            // What the tracery is drawn on is the whole ray; what is filled is as much of it
            // as has grown out from the button's centre - none while the game is off.
            // And no further than it had reached the frame before and grown since: a ray
            // that the page opens room for grows into it, from where it ended (owner,
            // 2026-12-06), as it grew out of the button.
            let ray = rays.len();
            let whole = edges;
            let edges: Vec<(f32, f32, f32)> = whole
                .iter()
                .map(|(at, leaves, clear)| {
                    let shown = reach.limit(ray, *at, clear.min(grown)).max(*leaves);
                    reach.note(ray, *at, shown);
                    (*at, *leaves, shown)
                })
                .collect();
            let base = mesh.vertices.len() as u32;
            for (k, (at, leaves, clear)) in edges.iter().enumerate().filter(|_| grown > 0.0) {
                // The tone changes its slope where the fade ends: a vertex there too.
                let knee = RAY_REACH.clamp(*leaves, *clear);
                for distance in [*leaves, knee, *clear] {
                    mesh.colored_vertex(origin + direction(*at) * distance, ray_tone(colour, distance));
                }
                if k > 0 {
                    let (a, b) = (base + 3 * k as u32 - 3, base + 3 * k as u32);
                    for step in 0..2 {
                        mesh.add_triangle(a + step, a + step + 1, b + step + 1);
                        mesh.add_triangle(a + step, b + step + 1, b + step);
                    }
                }
            }
            // Soft along its two sides, and along each shadow's edge: where one slice is
            // clear further than the next, the longer one's side shows.
            if let (Some(first), Some(last), true) = (edges.first(), edges.last(), grown > 0.0) {
                let sides = [(first, -clockwise(first.0)), (last, clockwise(last.0))];
                for ((at, leaves, clear), aside) in sides {
                    ray_feather(&mut mesh, origin, direction(*at), (*leaves, *clear), aside, colour, pixel);
                }
            }
            for pair in edges.windows(2) {
                let ((a, _, clear_a), (b, _, clear_b)) = (pair[0], pair[1]);
                if (clear_a - clear_b).abs() <= 2.0 * pixel {
                    continue;
                }
                let (at, aside, span) = if clear_a > clear_b {
                    (a, clockwise(a), (clear_b, clear_a))
                } else {
                    (b, -clockwise(b), (clear_a, clear_b))
                };
                ray_feather(&mut mesh, origin, direction(at), span, aside, colour, pixel);
            }
            // The tracery is drawn on the whole ray, but only as far as the ray has reached:
            // grown into new room, its lines follow it there.
            // And no further than the panel: the insides wait for the longest edge, and would
            // wait for a line running on out of sight.
            rays.push(RayDrawn {
                from,
                to,
                leaves: whole.iter().map(|(_, leaves, _)| *leaves).collect(),
                edges: whole
                    .iter()
                    .zip(&edges)
                    .map(|((at, leaves, clear), (_, _, shown))| {
                        let reached = if *shown < clear.min(grown) { *shown } else { *clear };
                        (*leaves, reached.min(way_out(origin, direction(*at), room)).max(*leaves))
                    })
                    .collect(),
            });
        }
    }
    (mesh, rays)
}

// ── The chosen one ───────────────────────────────────────────────────────────

/// The chosen one's rim: gold, lit from above as every rim is.
const CHOSEN_TONES: Tones = Tones {
    top: Color32::from_rgb(0xF4, 0xDC, 0x92),
    side: Color32::from_rgb(0xCF, 0xA4, 0x4A),
    bottom: Color32::from_rgb(0x86, 0x66, 0x28),
};

/// The chosen one's rays (owner, 2026-12-06): out from every point of its edge, square to it -
/// straight off its sides, fanning round its corners - plain, without the main button's
/// tracery, fading to nothing half its height out. How far apart they are along the edge, the
/// share of that each is wide, how strongly they show at the edge, and how long they take to
/// grow out when a choice is made.
const CHOSEN_RAY_PITCH: f32 = 7.0;
const CHOSEN_RAY_SHARE: f32 = 0.5;
const CHOSEN_RAY_ALPHA: f32 = 0.35;
const CHOSEN_RAY_GROW: f32 = 0.35;

/// The chosen one's rim, unless the keyboard's focus is on it, which shows first.
fn chosen_tones(tones: Tones, selected: bool, enabled: bool) -> Tones {
    if selected && enabled && tones != Tones::FOCUS {
        CHOSEN_TONES
    } else {
        tones
    }
}

/// A chosen one's rays to draw: its box and the box's corners, how far out they have grown, and
/// what they may be seen in.
#[derive(Clone, Copy)]
struct ChosenRay {
    rect: Rect,
    radii: [f32; 4],
    grown: f32,
}

/// The chosen ones noted on the card being laid out, painted under all of it by
/// [`RayField::paint`], so no choice beside one covers its rays on one side and lies under them
/// on the other.
#[derive(Clone, Default)]
struct ChosenRays {
    layer: Option<egui::LayerId>,
    rays: Vec<ChosenRay>,
}

fn chosen_rays_id() -> egui::Id {
    egui::Id::new("civ5vp-chosen-rays")
}

/// The rays round the choice `response` is, its box `rect` with corners `radii`, when it is the
/// chosen one: grown out as it is chosen, gone as it is not.
fn chosen_rays(
    ui: &egui::Ui,
    response: &egui::Response,
    rect: Rect,
    radii: [f32; 4],
    selected: bool,
) {
    let on = selected && response.enabled();
    let grown = ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("chosen-rays"),
        on,
        CHOSEN_RAY_GROW,
        egui::emath::easing::cubic_out,
    );
    if grown <= 0.0 {
        return;
    }
    let ray = ChosenRay { rect, radii, grown };
    let layer = ui.layer_id();
    let noted = ui.ctx().data_mut(|data| {
        let noted = data.get_temp_mut_or_default::<ChosenRays>(chosen_rays_id());
        let ours = noted.layer == Some(layer);
        if ours {
            noted.rays.push(ray);
        }
        ours
    });
    // Off a card with rays: under what comes after it, at least.
    if !noted {
        ui.painter().add(chosen_ray_mesh(&[ray], pixel_of(ui)));
    }
}

/// A point on the edge of `rect` with corners `radii` (top left, then clockwise), `along` the
/// edge clockwise from the middle of its top, and the way out of the box there.
fn edge_at(rect: Rect, radii: [f32; 4], along: f32) -> (Pos2, egui::Vec2) {
    let [nw, ne, se, sw] = radii;
    let quarter = std::f32::consts::FRAC_PI_2;
    let (w, h) = (rect.width(), rect.height());
    // Each run of the edge: its length, and the point and way out along it.
    let line = |from: Pos2, way: egui::Vec2, out: egui::Vec2| {
        move |t: f32| (from + way * t, out)
    };
    let round = |centre: Pos2, radius: f32, start: f32| {
        move |t: f32| {
            let angle = start + t / radius.max(f32::EPSILON);
            let out = vec2(angle.cos(), angle.sin());
            (centre + out * radius, out)
        }
    };
    type Run = (f32, Box<dyn Fn(f32) -> (Pos2, egui::Vec2)>);
    let runs: [Run; 9] = [
        (
            w / 2.0 - ne,
            Box::new(line(rect.center_top(), vec2(1.0, 0.0), vec2(0.0, -1.0))),
        ),
        (
            ne * quarter,
            Box::new(round(rect.right_top() + vec2(-ne, ne), ne, -quarter)),
        ),
        (
            h - ne - se,
            Box::new(line(rect.right_top() + vec2(0.0, ne), vec2(0.0, 1.0), vec2(1.0, 0.0))),
        ),
        (
            se * quarter,
            Box::new(round(rect.right_bottom() + vec2(-se, -se), se, 0.0)),
        ),
        (
            w - se - sw,
            Box::new(line(rect.right_bottom() - vec2(se, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0))),
        ),
        (
            sw * quarter,
            Box::new(round(rect.left_bottom() + vec2(sw, -sw), sw, quarter)),
        ),
        (
            h - sw - nw,
            Box::new(line(rect.left_bottom() - vec2(0.0, sw), vec2(0.0, -1.0), vec2(-1.0, 0.0))),
        ),
        (
            nw * quarter,
            Box::new(round(rect.left_top() + vec2(nw, nw), nw, 2.0 * quarter)),
        ),
        (
            w / 2.0 - nw,
            Box::new(line(rect.left_top() + vec2(nw, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0))),
        ),
    ];
    let whole: f32 = runs.iter().map(|(length, _)| length.max(0.0)).sum();
    let mut left = along.rem_euclid(whole.max(f32::EPSILON));
    for (length, at) in &runs {
        let length = length.max(0.0);
        if left <= length {
            return at(left);
        }
        left -= length;
    }
    (runs[0].1)(0.0)
}

/// The length of the edge of `rect` with corners `radii`.
fn edge_length(rect: Rect, radii: [f32; 4]) -> f32 {
    let straight = 2.0 * (rect.width() + rect.height()) - 2.0 * radii.iter().sum::<f32>();
    straight + std::f32::consts::FRAC_PI_2 * radii.iter().sum::<f32>()
}

/// The chosen ones' rays, as one mesh: from the middle of each box's top, evenly round its edge,
/// each square to the edge it leaves, fading fast - its strength falling with the square of the
/// way out - to nothing half the box's height out. Soft along their sides, a `pixel` wide.
fn chosen_ray_mesh(rays: &[ChosenRay], pixel: f32) -> Shape {
    const STOPS: usize = 5;
    let colour = theme::QUIET_TOP
        .lerp_to_gamma(theme::GOLD, 0.5)
        .gamma_multiply(CHOSEN_RAY_ALPHA);
    let mut mesh = egui::Mesh::default();
    for ray in rays {
        let ChosenRay { rect, radii, grown } = *ray;
        let reach = rect.height() / 2.0;
        let out = reach * grown;
        let length = edge_length(rect, radii);
        // An even count, so the rays either side of the middle mirror each other.
        let count = ((length / CHOSEN_RAY_PITCH / 2.0).round() as usize).max(2) * 2;
        let pitch = length / count as f32;
        let width = pitch * CHOSEN_RAY_SHARE;
        let slices = (width / pixel).ceil().max(1.0) as usize;
        let tone =
            |distance: f32| colour.gamma_multiply((1.0 - distance / reach).max(0.0).powi(2));
        let distances: Vec<f32> = (0..STOPS)
            .map(|k| out * k as f32 / (STOPS - 1) as f32)
            .collect();
        for k in 0..count {
            let middle = k as f32 * pitch;
            let edges: Vec<(Pos2, egui::Vec2)> = (0..=slices)
                .map(|j| {
                    let along = middle - width / 2.0 + width * j as f32 / slices as f32;
                    edge_at(rect, radii, along)
                })
                .collect();
            let base = mesh.vertices.len() as u32;
            for (point, way) in &edges {
                for distance in &distances {
                    mesh.colored_vertex(*point + *way * *distance, tone(*distance));
                }
            }
            let stops = STOPS as u32;
            for j in 0..slices as u32 {
                let (a, b) = (base + j * stops, base + (j + 1) * stops);
                for step in 0..stops - 1 {
                    mesh.add_triangle(a + step, b + step, b + step + 1);
                    mesh.add_triangle(a + step, b + step + 1, a + step + 1);
                }
            }
            // Soft along both sides: the side's tones fading to nothing a pixel aside.
            let sides = [(edges[0], -1.0_f32), (edges[slices], 1.0)];
            for ((point, way), aside) in sides {
                let along = vec2(-way.y, way.x) * aside * pixel;
                let base = mesh.vertices.len() as u32;
                for distance in &distances {
                    let at = point + way * *distance;
                    mesh.colored_vertex(at, tone(*distance));
                    mesh.colored_vertex(at + along, Color32::TRANSPARENT);
                }
                for step in 0..stops - 1 {
                    let a = base + 2 * step;
                    mesh.add_triangle(a, a + 1, a + 3);
                    mesh.add_triangle(a, a + 3, a + 2);
                }
            }
        }
    }
    Shape::mesh(mesh)
}

/// The medallion's label in spaced capitals `size` high, its lines centred.
fn plaque_label(ui: &egui::Ui, caps: &str, colour: Color32, size: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..Default::default()
    };
    job.wrap.max_width = f32::INFINITY;
    job.append(
        caps,
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::proportional(size),
            color: colour,
            extra_letter_spacing: size * MEDAL_TRACKING,
            ..Default::default()
        },
    );
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}


fn sized_primary_button(
    ui: &mut egui::Ui,
    enabled: bool,
    label: &str,
    size: egui::Vec2,
) -> egui::Response {
    button(
        ui,
        enabled,
        egui::Button::new(
            egui::RichText::new(label)
                .size(theme::BUTTON_LARGE_SIZE)
                .color(if enabled {
                    theme::PARCHMENT_BRIGHT
                } else {
                    theme::PARCHMENT_DIM
                }),
        )
        .min_size(size),
    )
}

/// Ground reserved under a widget, painted once the widget has reported its rectangle and
/// what state it is in.
///
/// egui's own frame has one flat border colour, and the rim is three; so the widget is added
/// with its own fill and border suppressed, and this paints the box underneath. Reserved
/// *before* the widget so it lands behind it.
#[must_use = "a plate that is never settled leaves its widget with no frame at all"]
pub struct Plate(egui::layers::ShapeIdx);

/// Reserve the ground under the next widget added to `ui`.
pub fn plate(ui: &egui::Ui) -> Plate {
    Plate(ui.painter().add(Shape::Noop))
}

impl Plate {
    /// The box for something that is pressed: raised navy, lit when the pointer is on it or it
    /// is held down, its rim brightened by keyboard focus; sunk to the panel in the quiet rim
    /// while it cannot be used.
    pub fn settle(self, ui: &egui::Ui, response: &egui::Response) {
        let tones = tones_for(response);
        let fill = if !response.enabled() {
            theme::PANEL_NAVY
        } else if tones == Tones::PANEL {
            theme::RAISED_NAVY
        } else {
            theme::RAISED_HOVER
        };
        ray_block(ui, RayBlock::rounded(response.rect, [RADIUS; 4]));
        ui.painter()
            .set(self.0, shaded_box(ui, response.rect, RADIUS, fill, tones));
    }

    /// The box for a field: sunk into a well, lifted to the panel's tone while it is being
    /// typed in. Its rim stays the panel's; only a field that cannot be used goes quiet.
    pub fn settle_well(self, ui: &egui::Ui, response: &egui::Response) {
        let (fill, tones) = if !response.enabled() {
            (theme::WELL_NAVY, Tones::QUIET)
        } else if response.has_focus() {
            (theme::PANEL_NAVY, Tones::PANEL)
        } else {
            (theme::WELL_NAVY, Tones::PANEL)
        };
        ui.painter()
            .set(self.0, rimmed_box(ui, response.rect, RADIUS, fill, tones));
    }
}

/// Blank the fill and border egui would paint for a widget, so a [`Plate`] can be painted in
/// their place.
///
/// [`button`] and [`text_field`] say this on the widget's own builder, which is tidier. This
/// is for the ones whose builder has no such setting - `ComboBox` has neither a fill nor a
/// stroke - and so has to be told through the style instead. Set it on a scoped `Ui`, and
/// restore it inside anything that widget opens: a dropdown's rows need their real colours to
/// show which one the pointer is on.
pub fn blank_frames(ui: &mut egui::Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.bg_fill = Color32::TRANSPARENT;
        state.weak_bg_fill = Color32::TRANSPARENT;
        state.bg_stroke = Stroke::NONE;
    }
}

/// A button in the rim: egui's own, with its frame suppressed and the box painted under it.
/// Sizing, sense, focus and keyboard handling stay egui's.
pub fn button(ui: &mut egui::Ui, enabled: bool, button: egui::Button<'_>) -> egui::Response {
    let plate = plate(ui);
    let response = ui.add_enabled(
        enabled,
        button.fill(Color32::TRANSPARENT).stroke(Stroke::NONE),
    );
    plate.settle(ui, &response);
    response
}

/// A single-line text box in a well, on the same terms as [`button`].
///
/// The margin is set here because a frameless `TextEdit` puts its text hard against the edge
/// of its rectangle, and the box needs the same room egui's own frame would have taken.
pub fn text_field(ui: &mut egui::Ui, field: egui::TextEdit<'_>) -> egui::Response {
    let plate = plate(ui);
    let response = ui.add(
        // An empty frame, not egui's. The room for the text goes on that frame and not
        // through `TextEdit::margin`, which egui only consults when it is building the frame
        // itself - hand it one and the margin is silently dropped.
        field.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(
            TEXT_FIELD_MARGIN.0,
            TEXT_FIELD_MARGIN.1,
        ))),
    );
    plate.settle_well(ui, &response);
    response
}

/// How far a path box's text sits inside its box.
const TEXT_FIELD_MARGIN: (i8, i8) = (8, 4);

// ── Choices ──────────────────────────────────────────────────────────────────

/// One of a few choices, as the Civilopedia's settings make one: each a raised button, the one
/// made lit - Raised hover - with its name in Gold bright, as a dropdown's chosen line. To a
/// screen reader each is a radio button, checked or not.
pub fn choice_value<T: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    chosen: T,
    label: &str,
) -> egui::Response {
    let selected = *current == chosen;
    let enabled = ui.is_enabled();
    // A choice that cannot be changed still shows which it is: its gold, quieter.
    let ink = match (enabled, selected) {
        (false, true) => theme::GOLD,
        (false, false) => theme::PARCHMENT_DIM,
        (true, true) => theme::GOLD_BRIGHT,
        (true, false) => theme::PARCHMENT_BRIGHT,
    };
    let ground = plate(ui);
    let mut response = ui.add(
        egui::Button::new(egui::RichText::new(label).color(ink))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .min_size(vec2(0.0, CHOICE_HEIGHT)),
    );
    let tones = tones_for(&response);
    let fill = if !enabled {
        theme::PANEL_NAVY
    } else if selected || tones != Tones::PANEL {
        theme::RAISED_HOVER
    } else {
        theme::RAISED_NAVY
    };
    let rect = response.rect;
    ray_block(ui, RayBlock::rounded(rect, [RADIUS; 4]));
    chosen_rays(ui, &response, rect, [RADIUS; 4], selected);
    let tones = chosen_tones(tones, selected, enabled);
    ui.painter()
        .set(ground.0, shaded_box(ui, rect, RADIUS, fill, tones));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, label)
    });
    if response.clicked() && !selected {
        *current = chosen;
        response.mark_changed();
    }
    response
}

/// A choice with a picture: the Civilopedia's card, as the emblem dropdown's lines - the
/// picture in the game's ring as the card's left edge, a box from under the ring's centre
/// holding the words (visual-language.md, *Emblem choice*). Otherwise a [`choice_value`]: the
/// one made lit, its words Gold bright; sunk while the choice cannot be taken.
pub fn emblem_choice<T: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    chosen: T,
    label: &str,
    icon: ChoiceIcon,
) -> egui::Response {
    let selected = *current == chosen;
    let enabled = ui.is_enabled();
    let words = egui::WidgetText::from(egui::RichText::new(label)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = vec2(CARD_RING + CARD_GAP + words.size().x + CARD_END, CARD_RING);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    let tones = tones_for(&response);
    let fill = if !enabled {
        theme::PANEL_NAVY
    } else if selected || tones != Tones::PANEL {
        theme::RAISED_HOVER
    } else {
        theme::RAISED_NAVY
    };
    let ink = match (enabled, selected) {
        (false, true) => theme::GOLD,
        (false, false) => theme::PARCHMENT_DIM,
        (true, true) => theme::GOLD_BRIGHT,
        (true, false) if tones != Tones::PANEL => theme::PARCHMENT_BRIGHT,
        (true, false) => theme::PARCHMENT,
    };
    let brightness = match (enabled, selected) {
        (false, _) => RING_SUNK,
        (true, true) => 1.0,
        (true, false) if tones != Tones::PANEL => RING_ACTIVE,
        (true, false) => RING_QUIET,
    };
    let end = rect.height() / 2.0;
    chosen_rays(ui, &response, rect, [end, CARD_RADIUS, CARD_RADIUS, end], selected);
    let ring = card(ui, rect, fill, chosen_tones(tones, selected, enabled), true);
    if let Some(texture) = icon.texture(ui.ctx()) {
        picture_emblem(ui, ring, brightness, texture.id(), icon.placement());
    } else {
        emblem(ui, ring, brightness, &[]);
    }
    card_words(ui, ring, &words, None, ink);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, label)
    });
    if response.clicked() && !selected {
        *current = chosen;
        response.mark_changed();
    }
    response
}

/// A choice with letters on its ring - the emblem dropdown's line, standing on its own beside
/// its siblings: the editions of Vox Populi side by side. `shown` is on the card, short enough
/// for four in a row; `spoken` is the whole name, for a screen reader and the tests. Under the
/// pointer, the ring says what its letters stand for and the words say `tip`, as the dropdown's
/// cards did.
pub fn lettered_choice<T: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    chosen: T,
    letters: &[&str],
    shown: &str,
    spoken: &str,
    tip: Option<&str>,
) -> egui::Response {
    let selected = *current == chosen;
    let enabled = ui.is_enabled();
    let words = egui::WidgetText::from(egui::RichText::new(shown)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = vec2(CARD_RING + CARD_GAP + words.size().x + CARD_END, CARD_RING);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    let tones = tones_for(&response);
    let fill = if !enabled {
        theme::PANEL_NAVY
    } else if selected || tones != Tones::PANEL {
        theme::RAISED_HOVER
    } else {
        theme::RAISED_NAVY
    };
    let ink = match (enabled, selected) {
        (false, true) => theme::GOLD,
        (false, false) => theme::PARCHMENT_DIM,
        (true, true) => theme::GOLD_BRIGHT,
        (true, false) if tones != Tones::PANEL => theme::PARCHMENT_BRIGHT,
        (true, false) => theme::PARCHMENT,
    };
    let brightness = match (enabled, selected) {
        (false, _) => RING_SUNK,
        (true, true) => 1.0,
        (true, false) if tones != Tones::PANEL => RING_ACTIVE,
        (true, false) => RING_QUIET,
    };
    let end = rect.height() / 2.0;
    chosen_rays(ui, &response, rect, [end, CARD_RADIUS, CARD_RADIUS, end], selected);
    let ring = card(ui, rect, fill, chosen_tones(tones, selected, enabled), true);
    emblem(ui, ring, brightness, letters);
    card_words(ui, ring, &words, None, ink);
    if tip_shown(&response) && ui.rect_contains_pointer(ring) {
        show_tip(&response, emblem_tip(letters).into());
    } else if let Some(tip) = tip.filter(|_| tip_shown(&response)) {
        show_tip(&response, tip.into());
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, spoken)
    });
    if response.clicked() && !selected {
        *current = chosen;
        response.mark_changed();
    }
    response
}

/// A picture a choice button can carry before its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceIcon {
    /// The 64-bit patch's logo.
    Patch64,
    /// The Community Patch badge the Vox Populi release installers have always worn.
    CommunityPatchInstaller,
}

/// How a [`ChoiceIcon`]'s picture lies over its ring - always drawn after the ring, on top of it.
#[derive(Debug, Clone, Copy)]
enum Placement {
    /// The whole picture, sized so that its shape's corners - `corners` of the picture's side
    /// from the shape's centre - touch the frame's inner edge, and the shape's centre, `centre`
    /// picture sides from the square's, on the hole's: art with its own outline, whatever of it
    /// lies further out reaching over the gold.
    Over { corners: f32, centre: egui::Vec2 },
    /// The middle `share` of the picture's width, as a disc `over_hole` of the hole's radius:
    /// square art cut to its round part.
    Medallion { share: f32, over_hole: f32 },
}

impl ChoiceIcon {
    fn png(self) -> &'static [u8] {
        match self {
            Self::Patch64 => include_bytes!("../../../assets/icon/VP64_logo.png"),
            Self::CommunityPatchInstaller => {
                include_bytes!("../../../assets/icon/CP_installer.png")
            }
        }
    }

    /// How the picture lies over the ring.
    fn placement(self) -> Placement {
        match self {
            // The big hexagon's corners on the frame's inner edge; the leaves and the small
            // "64" hexagon, further out, spill over the gold. Measured in the 945 px logo: the
            // corners 387 px from a centre 1 px left of and 3.5 px above the square's.
            Self::Patch64 => Placement::Over {
                corners: 387.0 / 945.0,
                centre: vec2(-1.0 / 945.0, -3.5 / 945.0),
            },
            // The badge's round picture out to its own thin gold rim (r 84 of 256), without
            // the black line, the bands and the bars round it - filling the hole and a hair of
            // the ring's inner edge, so no black shows between them.
            Self::CommunityPatchInstaller => Placement::Medallion {
                share: 168.0 / 256.0,
                over_hole: 1.05,
            },
        }
    }

    /// Decoded once, then kept on the context. `None` for a picture that would not decode -
    /// the button then carries its words alone.
    fn texture(self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let id = egui::Id::new(("civ5vp-choice-icon", self as u8));
        if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
            return Some(texture);
        }
        let picture = image::load_from_memory_with_format(self.png(), image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let size = [picture.width() as usize, picture.height() as usize];
        let texture = ctx.load_texture(
            format!("choice-icon-{}", self as u8),
            egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw()),
            egui::TextureOptions {
                mipmap_mode: Some(egui::TextureFilter::Linear),
                ..egui::TextureOptions::LINEAR
            },
        );
        ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture)
    }
}

/// A choice button's height: a checkbox's, so the two sit level.
const CHOICE_HEIGHT: f32 = 30.0;

/// The mark a link's emblem carries, engraved on the glass as the Civilopedia's link buttons
/// carry theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMark {
    /// CivFanatics: the game's Freedom torch, read from the player's game. Without the game's
    /// art the emblem carries the letters "CF".
    Torch,
    /// GitHub's mark, from its brand kit.
    GitHub,
    /// Discord's mark, from its brand kit.
    Discord,
}

/// A link's emblem: its place's mark and, for Vox Populi's own part of CivFanatics, that part's
/// letters beside the mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkEmblem {
    pub mark: LinkMark,
    pub letters: Option<&'static str>,
}

impl LinkMark {
    /// The mark as a white picture, as large as it comes; `None` when it cannot be had.
    fn picture(self, ctx: &egui::Context) -> Option<Arc<egui::ColorImage>> {
        let png: &[u8] = match self {
            Self::Torch => return art(ctx).and_then(|art| art.torch),
            Self::GitHub => include_bytes!("../../../assets/icon/link_github.png"),
            Self::Discord => include_bytes!("../../../assets/icon/link_discord.png"),
        };
        let id = egui::Id::new(("civ5vp-link-mark", self as u8));
        if let Some(picture) = ctx.data(|data| data.get_temp::<Arc<egui::ColorImage>>(id)) {
            return Some(picture);
        }
        let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let size = [decoded.width() as usize, decoded.height() as usize];
        let picture = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
            size,
            decoded.as_raw(),
        ));
        ctx.data_mut(|data| data.insert_temp(id, picture.clone()));
        Some(picture)
    }

    /// The mark `size` screen pixels large, each of its pixels the average of what of the
    /// picture lies under it - as the Civilopedia shrinks its logos to each width it serves,
    /// where a texture stretched by the graphics card shows steps. Kept for each size asked.
    fn sized(self, ctx: &egui::Context, size: [usize; 2]) -> Option<egui::TextureId> {
        // The torch is the game's, and another game folder may bring another.
        let picture = self.picture(ctx)?;
        let id = egui::Id::new((
            "civ5vp-link-mark-sized",
            self as u8,
            size,
            Arc::as_ptr(&picture) as usize,
        ));
        if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
            return Some(texture.id());
        }
        let texture = ctx.load_texture(
            format!("link-mark-{}-{}x{}", self as u8, size[0], size[1]),
            averaged(&picture, size),
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture.id())
    }

    /// The mark's longer side as a share of the glass's radius: the Civilopedia's logos span
    /// about seven tenths of the disc, its torch, drawn on the diagonal, a little less.
    fn span(self) -> f32 {
        match self {
            Self::Torch => 1.3,
            Self::GitHub => 1.42,
            Self::Discord => 1.36,
        }
    }
}

/// A link out of the installer, as the Civilopedia's card: the place's mark engraved on the
/// glass in the game's ring as the card's left edge, a box from under the ring's centre holding
/// the words (visual-language.md, *Link card*). Shaded as a line of the emblem dropdown: quiet
/// at rest, lit under the pointer. Clicked, the caller opens the link.
pub fn link_card(ui: &mut egui::Ui, label: &str, emblem: LinkEmblem) -> egui::Response {
    link_card_tall(ui, label, emblem, CARD_RING)
}

/// A link card for the top bar: [`link_card`], as tall as the band has room for between its
/// rules.
pub fn bar_link_card(ui: &mut egui::Ui, label: &str, emblem: LinkEmblem) -> egui::Response {
    link_card_tall(ui, label, emblem, BAR_CARD)
}

/// How wide [`bar_link_card`] draws `label`'s card.
pub fn bar_link_card_width(ui: &egui::Ui, label: &str) -> f32 {
    BAR_CARD + CARD_GAP + link_words(ui, label).size().x + CARD_END
}

/// A link card in the top bar: clear of each rule by two points.
const BAR_CARD: f32 = TOP_BAND - 2.0 * RIM - 4.0;

fn link_card_tall(
    ui: &mut egui::Ui,
    label: &str,
    emblem: LinkEmblem,
    tall: f32,
) -> egui::Response {
    let words = link_words(ui, label);
    let size = vec2(tall + CARD_GAP + words.size().x + CARD_END, tall);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let tones = tones_for(&response);
    let lit = tones != Tones::PANEL;
    let fill = if lit {
        theme::RAISED_HOVER
    } else {
        theme::RAISED_NAVY
    };
    let ink = if lit {
        theme::PARCHMENT_BRIGHT
    } else {
        theme::PARCHMENT
    };
    let brightness = if lit { 1.0 } else { RING_ACTIVE };
    let ring = card(ui, rect, fill, tones, true);
    link_emblem(ui, ring, brightness, emblem);
    card_words(ui, ring, &words, None, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn link_words(ui: &egui::Ui, label: &str) -> Arc<egui::Galley> {
    egui::WidgetText::from(egui::RichText::new(label)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    )
}

/// How wide [`link_card`] draws `label`'s card: for a row of them that must know whether it fits.
pub fn link_card_width(ui: &egui::Ui, label: &str) -> f32 {
    CARD_RING + CARD_GAP + link_words(ui, label).size().x + CARD_END
}

/// `picture` shrunk to `size` pixels: each new pixel the average of the pixels under it, edge
/// pixels by the share of them it covers - how opaque by itself, the tone by how opaque.
fn averaged(picture: &egui::ColorImage, size: [usize; 2]) -> egui::ColorImage {
    let [from_w, from_h] = picture.size;
    let [w, h] = [size[0].max(1), size[1].max(1)];
    // The pixels of one row or column a new pixel covers, each with the share covered.
    let spans = |new: usize, old: usize| -> Vec<Vec<(usize, f32)>> {
        let step = old as f32 / new as f32;
        (0..new)
            .map(|at| {
                let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
                (start.floor() as usize..(end.ceil() as usize).min(old))
                    .map(|k| (k, (end.min(k as f32 + 1.0) - start.max(k as f32)).max(0.0)))
                    .collect()
            })
            .collect()
    };
    let (across, down) = (spans(w, from_w), spans(h, from_h));
    let mut pixels = Vec::with_capacity(w * h);
    for rows in &down {
        for columns in &across {
            let (mut tone, mut opaque, mut area) = (0.0_f32, 0.0_f32, 0.0_f32);
            for &(y, tall) in rows {
                for &(x, wide) in columns {
                    let [r, _, _, a] = picture.pixels[y * from_w + x].to_srgba_unmultiplied();
                    let share = tall * wide;
                    tone += f32::from(r) * f32::from(a) * share;
                    opaque += f32::from(a) * share;
                    area += share;
                }
            }
            let grey = if opaque > 0.0 { (tone / opaque).round() as u8 } else { 255 };
            let alpha = if area > 0.0 { (opaque / area).round() as u8 } else { 0 };
            pixels.push(Color32::from_rgba_unmultiplied(grey, grey, grey, alpha));
        }
    }
    egui::ColorImage::new([w, h], pixels)
}

/// [`emblem`] with a link's mark engraved on its glass, and its letters under the mark.
fn link_emblem(ui: &egui::Ui, ring: Rect, brightness: f32, link: LinkEmblem) {
    let Some(picture) = link.mark.picture(ui.ctx()) else {
        // No torch without the game's art: the place's initials, over the part's letters.
        let lines: Vec<&str> = ["CF"].into_iter().chain(link.letters).collect();
        emblem(ui, ring, brightness, &lines);
        return;
    };
    emblem(ui, ring, brightness, &[]);
    let k = ring.width() / (2.0 * RING_RADIUS);
    let centre = ring.center() + (HOLE_CENTRE - RING_CENTRE) * k;
    let radius = HOLE_RADIUS * k;
    let span = link.mark.span();
    let aspect = picture.size[0] as f32 / picture.size[1].max(1) as f32;
    let mark = link.mark;
    match link.letters {
        None => engrave_mark(ui, centre, radius, mark, aspect, radius * span),
        Some(letters) => {
            // The mark smaller and higher, the letters under it: together they keep to the
            // share of the glass a mark alone has.
            // The torch runs from the lower left to the upper right: moved to the upper left,
            // it leaves the lower right to the letters. Another mark stands over them.
            let place = match link.mark {
                LinkMark::Torch => (vec2(-0.2, -0.16), 0.84, vec2(0.36, 0.48), 0.64),
                _ => (vec2(0.0, -0.3), 0.64, vec2(0.0, 0.54), 0.6),
            };
            let (mark_at, shrink, letters_at, letters_room) = place;
            engrave_mark(
                ui,
                centre + mark_at * radius,
                radius,
                mark,
                aspect,
                radius * span * shrink,
            );
            engrave(
                ui,
                centre + letters_at * radius,
                radius * letters_room,
                &[letters],
            );
        }
    }
}

/// A mark engraved on the glass at `centre`, its longer side `side` long, as [`engrave`]
/// engraves letters: a soft dark shadow cast down and a little right - in the glass's own pixels,
/// `radius` being the glass's - then the mark in the engraving's gradient, cream at its top
/// darkening to gold at its foot. The mark is made at the very pixels it is drawn on
/// ([`LinkMark::sized`]) and laid on whole pixels, so none of it is stretched.
fn engrave_mark(
    ui: &egui::Ui,
    centre: Pos2,
    radius: f32,
    mark: LinkMark,
    aspect: f32,
    side: f32,
) {
    let ppp = ui.ctx().pixels_per_point();
    let size = if aspect >= 1.0 {
        vec2(side, side / aspect)
    } else {
        vec2(side * aspect, side)
    };
    let pixels = [
        ((size.x * ppp).round() as usize).max(1),
        ((size.y * ppp).round() as usize).max(1),
    ];
    let Some(picture) = mark.sized(ui.ctx(), pixels) else {
        return;
    };
    let size = vec2(pixels[0] as f32, pixels[1] as f32) / ppp;
    let corner = (centre - size / 2.0).round_to_pixels(ppp);
    let rect = Rect::from_min_size(corner, size);
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let painter = ui.painter();
    let unit = radius / DISC_RADIUS;
    let cast = vec2(0.45, 0.9) * unit;
    let spread = 0.7 * unit;
    painter.image(
        picture,
        rect.translate(cast),
        whole,
        Color32::from_black_alpha(115),
    );
    for step in 0..6 {
        let angle = std::f32::consts::TAU * step as f32 / 6.0;
        painter.image(
            picture,
            rect.translate(cast + spread * vec2(angle.cos(), angle.sin())),
            whole,
            Color32::from_black_alpha(30),
        );
    }
    // One band of the picture between each two of the gradient's stops.
    let mut mesh = egui::Mesh::with_texture(picture);
    for (t, colour) in ENGRAVING {
        let y = rect.top() + t * rect.height();
        let first = mesh.vertices.len() as u32;
        for (x, u) in [(rect.left(), 0.0), (rect.right(), 1.0)] {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(x, y),
                uv: pos2(u, t),
                color: colour,
            });
        }
        if first >= 2 {
            mesh.add_triangle(first - 2, first - 1, first);
            mesh.add_triangle(first, first - 1, first + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// A checkbox: the game's round check from its Mods menu, as the Civilopedia draws every
/// checkbox (2026-11-26) - dark glass with a faint tick, bright green with a white one ticked,
/// lit under the pointer, darker pressed and when it cannot be used - [`CHECK_DIAMETER`] across.
pub fn checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    let ticked = *checked;
    let check = art(ui.ctx()).and_then(|art| art.check);
    let mut response = choice(
        ui,
        egui::WidgetType::Checkbox,
        ticked,
        label,
        CHECK_DIAMETER,
        |painter, mark, tones, ppp, response| {
            let state = if !response.enabled() {
                3
            } else if response.is_pointer_button_down_on() {
                2
            } else if response.hovered() {
                1
            } else {
                0
            } + if ticked { 4 } else { 0 };
            match &check {
                Some(states) => {
                    painter.image(
                        states[state].id(),
                        mark,
                        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => {
                    painter.add(drawn_check(mark, state, 1.0 / ppp));
                }
            }
            if tones == Tones::FOCUS {
                painter.circle_stroke(
                    mark.center(),
                    mark.width() / 2.0 + 2.0,
                    Stroke::new(2.0, Tones::FOCUS.top),
                );
            }
        },
    );
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    response
}

/// A checkbox's circle across: the Civilopedia's, an entry chip's ring.
pub const CHECK_DIAMETER: f32 = 30.0;

/// The round check's glass, top to foot, at these heights as shares of its radius from the
/// centre, in each of its eight states (unticked at rest, lit, pressed, disabled; then ticked):
/// sampled from the game's art, for drawing it without.
const CHECK_GLASS_HEIGHTS: [f32; 5] = [-0.79, -0.48, -0.16, 0.48, 0.79];
const CHECK_GLASS: [[u32; 5]; 4] = [
    [0x748E71, 0x476544, 0x274425, 0x12312A, 0x092D4A],
    [0x8CC981, 0x519D49, 0x2D8020, 0x176023, 0x1B5721],
    [0x8DA487, 0x4B6A48, 0x244520, 0x092C27, 0x112821],
    [0xBFFF92, 0x72F554, 0x45E61A, 0x43CC1D, 0x3FCC26],
];
const CHECK_GLASS_TICKED: [u32; 5] = [0xBAFFAB, 0x78FF69, 0x5CED43, 0x5FD74E, 0x2B9B4E];
/// The ring's hole, as a share of its outer radius.
const CHECK_HOLE: f32 = 0.84;

/// The round check drawn in code, in `state` (as [`checkbox`] numbers them), filling `mark`:
/// the gold ring the emblem's drawn ring is, round glass of the state's tones, and its tick.
fn drawn_check(mark: Rect, state: usize, pixel: f32) -> Shape {
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    // The game's states share their art: pressed ticked is lit unticked, disabled is disabled.
    let (glass, tick) = match state {
        0 => (CHECK_GLASS[0], 0x303737),
        1 | 2 | 6 => (CHECK_GLASS[1], 0x798266),
        3 | 7 => (CHECK_GLASS[2], 0x313738),
        4 => (CHECK_GLASS_TICKED, 0xF5FFC7),
        _ => (CHECK_GLASS[3], 0xF7FDBE),
    };
    let centre = mark.center();
    let outer = mark.width() / 2.0;
    let hole = outer * CHECK_HOLE;
    let tone = |at: Pos2, _: f32| {
        let down = (at.y - centre.y) / hole;
        let stops: Vec<(f32, Color32)> = CHECK_GLASS_HEIGHTS
            .iter()
            .zip(glass)
            .map(|(height, hex)| (*height, rgb(hex)))
            .collect();
        stops
            .windows(2)
            .find(|pair| down <= pair[1].0)
            .map_or(stops[4].1, |pair| {
                lerp(
                    pair[0].1,
                    pair[1].1,
                    ((down - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0),
                )
            })
    };
    let mut mesh = egui::Mesh::default();
    let rings = 10;
    for ring in 0..rings {
        ring_band(
            &mut mesh,
            centre,
            hole * ring as f32 / rings as f32,
            hole * (ring + 1) as f32 / rings as f32,
            &tone,
        );
    }
    let at = |x: f32, y: f32| centre + outer * vec2(x, y);
    Shape::Vec(vec![
        Shape::mesh(mesh),
        drawn_ring(centre, outer, hole, Color32::WHITE, pixel),
        Shape::line(
            vec![at(-0.45, 0.02), at(-0.13, 0.33), at(0.47, -0.36)],
            Stroke::new(outer * 0.2, rgb(tick)),
        ),
    ])
}

/// A choice mark with its label: lays the two out as egui lays out its own, reports itself to
/// AccessKit as `kind`, and leaves the mark to `paint`, given a square on whole pixels and
/// the rim its state calls for.
fn choice(
    ui: &mut egui::Ui,
    kind: egui::WidgetType,
    selected: bool,
    label: &str,
    mark_size: f32,
    paint: impl FnOnce(&egui::Painter, Rect, Tones, f32, &egui::Response),
) -> egui::Response {
    let gap = ui.spacing().icon_spacing;
    let galley = egui::WidgetText::from(label).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            mark_size + gap + galley.size().x,
            galley.size().y.max(mark_size),
        ),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::selected(kind, ui.is_enabled(), selected, label));

    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let ppp = ui.ctx().pixels_per_point();
        // On whole pixels, so the rim's straight stretches are crisp.
        let mark = Rect::from_center_size(
            pos2(rect.left() + mark_size / 2.0, rect.center().y),
            egui::Vec2::splat(mark_size),
        )
        .round_to_pixels(ppp);
        // A step quieter than a button's: the quiet rim at rest, the panel's under the pointer.
        let tones = match tones_for(&response) {
            tones if tones == Tones::PANEL => Tones::QUIET,
            tones if tones == Tones::LIT => Tones::PANEL,
            tones => tones,
        };
        let words = Rect::from_min_size(
            pos2(
                rect.left() + mark_size + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley.size(),
        );
        ray_block(
            ui,
            RayBlock::disc(mark.center(), mark.width() / 2.0).with(RayBlock::text(words)),
        );
        paint(ui.painter(), mark, tones, ppp, &response);
        ui.painter().galley(
            pos2(
                rect.left() + mark_size + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            visuals.text_color(),
        );
    }
    response
}

// ── The emblem dropdown ──────────────────────────────────────────────────────

/// One line of an [`emblem_dropdown`]: the value it picks, the letters engraved on its emblem
/// (a line each), its words, and small print after them for what the words abbreviate.
pub struct EmblemChoice<T> {
    pub value: T,
    pub emblem: &'static [&'static str],
    pub label: &'static str,
    pub note: Option<&'static str>,
    /// What the choice is, under the pointer over its card in the open list.
    pub tip: Option<&'static str>,
}

/// A card's ring across, which is also the card's height: the Civilopedia's 32 px cards, grown
/// as the installer's lettering is larger than the Civilopedia's (16 to 15 and more).
const CARD_RING: f32 = 36.0;
/// The rounding of a card box's right end: the Civilopedia's card radius.
const CARD_RADIUS: f32 = 9.0;
/// Between the ring and the words, and the words and their note: the Civilopedia's 0.4 em.
const CARD_GAP: f32 = 7.0;
/// After the words, inside a card's right end: 0.6 em.
const CARD_END: f32 = 10.0;
/// Between the cards in the open list.
const CARD_SPACING: f32 = 3.0;
/// The open list's padding round its cards, across and down.
const LIST_PADDING: egui::Margin = egui::Margin::symmetric(8, 6);
/// Between the closed box and the list under it.
const LIST_GAP: f32 = 3.0;
/// The closed box's arrow, and how far in from the box's right edge it ends.
const ARROW: egui::Vec2 = vec2(9.0, 6.0);
const ARROW_INSET: f32 = 7.0;
/// How bright a card's ring is drawn in the list: at rest, and hovered or chosen.
const RING_QUIET: f32 = 0.68;
const RING_ACTIVE: f32 = 0.85;
/// A card's ring while its choice cannot be taken.
const RING_SUNK: f32 = 0.45;

/// What an emblem's letters stand for, said under the pointer over them (the owner,
/// 2026-12-03: hovering the letters tells what they mean).
pub fn emblem_meaning(letters: &str) -> Option<&'static str> {
    match letters {
        "CP" => Some("Community Patch"),
        "VP" => Some("Vox Populi"),
        "EUI" => Some("Enhanced User Interface"),
        "MOD" => Some("Only other mods, as a modpack"),
        _ => None,
    }
}

/// The tip over an emblem: each line's letters and what they stand for, one to a line.
fn emblem_tip(lines: &[&str]) -> String {
    lines
        .iter()
        .filter_map(|letters| Some(format!("{letters}: {}", emblem_meaning(letters)?)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A dropdown whose lines are the Civilopedia's cards: each an emblem in the game's ring as its
/// left edge, and a box from under the ring's centre holding the words. Closed, it is the chosen
/// line's card, raised, with an arrow at its right end; open, a list of the cards, the chosen
/// one's words in gold. To AccessKit it is a combo box called `name` whose value is the chosen
/// line's words, and each card an option. Under the pointer the box says `tip`, and over a
/// ring, what its letters stand for.
pub fn emblem_dropdown<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    id_salt: &str,
    name: &str,
    current: &mut T,
    choices: &[EmblemChoice<T>],
    tip: &str,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let popup_id = id.with("popup");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let texts: Vec<(Arc<egui::Galley>, Option<Arc<egui::Galley>>)> = choices
        .iter()
        .map(|choice| emblem_texts(ui, choice))
        .collect();
    // Every card is as wide as the longest line, and the box as wide as the list, so the list
    // hangs flush under the box.
    let words = texts
        .iter()
        .map(|(label, note)| {
            label.size().x + note.as_ref().map_or(0.0, |note| CARD_GAP + note.size().x)
        })
        .fold(0.0, f32::max);
    let list_frame = egui::Frame::menu(ui.style()).inner_margin(LIST_PADDING);
    let list_margin = list_frame.total_margin().sum().x;
    let width = (CARD_RING + CARD_GAP + words + CARD_END + list_margin)
        .max(CARD_RING + CARD_GAP + words + CARD_GAP + ARROW.x + ARROW_INSET);
    let card_width = width - list_margin;
    let chosen = choices
        .iter()
        .position(|choice| choice.value == *current)
        .unwrap_or(0);

    let (rect, _) = ui.allocate_exact_size(vec2(width, CARD_RING), egui::Sense::hover());
    let mut response = ui.interact(rect, id, egui::Sense::click());
    let label = choices.get(chosen).map_or("", |choice| choice.label);
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), name);
        info.current_text_value = Some(label.to_owned());
        info
    });
    if ui.is_rect_visible(rect) {
        let enabled = response.enabled();
        let tones = if enabled && open && !response.has_focus() {
            Tones::LIT
        } else {
            tones_for(&response)
        };
        let fill = match tones {
            _ if !enabled => theme::PANEL_NAVY,
            Tones::PANEL => theme::RAISED_NAVY,
            _ => theme::RAISED_HOVER,
        };
        let ink = if enabled {
            theme::PARCHMENT_BRIGHT
        } else {
            theme::PARCHMENT_DIM
        };
        let ring = card(ui, rect, fill, tones, true);
        if let (Some(choice), Some((label, note))) = (choices.get(chosen), texts.get(chosen)) {
            emblem(ui, ring, 1.0, choice.emblem);
            card_words(ui, ring, label, note.as_ref(), ink);
            if tip_shown(&response) && ui.rect_contains_pointer(ring) {
                show_tip(&response, emblem_tip(choice.emblem).into());
            } else if tip_shown(&response) {
                show_tip(&response, tip.into());
            }
        }
        let right = rect.right() - ARROW_INSET;
        let arrow = Rect::from_min_max(
            pos2(right - ARROW.x, rect.center().y - ARROW.y / 2.0),
            pos2(right, rect.center().y + ARROW.y / 2.0),
        );
        ui.painter().add(Shape::convex_polygon(
            vec![arrow.left_top(), arrow.right_top(), arrow.center_bottom()],
            ink,
            Stroke::NONE,
        ));
    }

    let mut changed = false;
    egui::Popup::menu(&response)
        .id(popup_id)
        .width(width)
        .gap(LIST_GAP)
        .frame(list_frame)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = CARD_SPACING;
            // The hovered card's tip, hung under the whole list once it is laid out.
            let mut tip = None;
            for (choice, (label, note)) in choices.iter().zip(&texts) {
                let selected = choice.value == *current;
                let (rect, row) =
                    ui.allocate_exact_size(vec2(card_width, CARD_RING), egui::Sense::click());
                row.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        selected,
                        choice.label,
                    )
                });
                if ui.is_rect_visible(rect) {
                    // At rest a card is quiet, its rim and ring dimmed; hovered, pressed or
                    // chosen it takes the panel's rim and a brighter ring, and hovered or
                    // pressed its fill lightens. The chosen one's words are gold.
                    let lit = row.hovered() || row.is_pointer_button_down_on();
                    let tones = if row.has_focus() && !row.hovered() {
                        Tones::FOCUS
                    } else if lit || selected {
                        Tones::PANEL
                    } else {
                        Tones::QUIET
                    };
                    let fill = if lit || row.has_focus() {
                        theme::RAISED_HOVER
                    } else {
                        theme::RAISED_NAVY
                    };
                    let ink = if selected {
                        theme::GOLD_BRIGHT
                    } else if lit || row.has_focus() {
                        theme::PARCHMENT_BRIGHT
                    } else {
                        theme::PARCHMENT
                    };
                    let brightness = if lit || selected || row.has_focus() {
                        RING_ACTIVE
                    } else {
                        RING_QUIET
                    };
                    let ring = card(ui, rect, fill, tones, true);
                    emblem(ui, ring, brightness, choice.emblem);
                    card_words(ui, ring, label, note.as_ref(), ink);
                    if tip_shown(&row) && ui.rect_contains_pointer(ring) {
                        tip = Some((row.clone(), emblem_tip(choice.emblem)));
                    } else if let Some(says) = choice.tip.filter(|_| tip_shown(&row)) {
                        tip = Some((row.clone(), says.to_owned()));
                    }
                }
                if row.clicked() && !selected {
                    *current = choice.value.clone();
                    changed = true;
                }
            }
            if let Some((row, says)) = tip {
                let list = ui.min_rect() + list_frame.total_margin();
                show_tip_under(&row, Some(list), says.into());
            }
        });
    if changed {
        response.mark_changed();
    }
    response
}

/// Open the [`emblem_dropdown`] that `ui` is about to show under `id_salt`.
pub fn open_emblem_dropdown(ui: &egui::Ui, id_salt: &str) {
    egui::Popup::open_id(ui.ctx(), ui.make_persistent_id(id_salt).with("popup"));
}

/// A line's words in the Body style, as a Civilopedia card's name is in the page's, and its note
/// in the Small one.
fn emblem_texts<T>(
    ui: &egui::Ui,
    choice: &EmblemChoice<T>,
) -> (Arc<egui::Galley>, Option<Arc<egui::Galley>>) {
    let galley = |text: egui::RichText, style: egui::TextStyle| {
        egui::WidgetText::from(text).into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            style,
        )
    };
    let label = galley(
        egui::RichText::new(choice.label).color(theme::PARCHMENT_BRIGHT),
        egui::TextStyle::Body,
    );
    let note = choice.note.map(|note| {
        galley(
            egui::RichText::new(note)
                .small()
                .color(theme::PARCHMENT_DIM),
            egui::TextStyle::Small,
        )
    });
    (label, note)
}

/// A card in `rect`: the square of its ring at its left, as tall as the card, and its box from
/// under the ring's centre to the card's right, so that the ring is the card's left edge and the
/// box's top and bottom run straight into the ring's tangents. The box's left end is square and
/// lies under the ring; its right end is rounded. `fill` inside a rim of `tones`, and the game's
/// shading over the fill if `shaded`. Returns the ring's square, for the emblem.
fn card(ui: &egui::Ui, rect: Rect, fill: Color32, tones: Tones, shaded: bool) -> Rect {
    let ppp = ui.ctx().pixels_per_point();
    let rect = rect.round_to_pixels(ppp);
    let ring = Rect::from_min_size(rect.min, egui::Vec2::splat(rect.height()));
    let body = Rect::from_min_max(pos2(ring.center().x, rect.top()), rect.max);
    let radii = [0.0, CARD_RADIUS, CARD_RADIUS, 0.0];
    ray_block(
        ui,
        RayBlock::disc(ring.center(), ring.height() / 2.0).with(RayBlock::rounded(body, radii)),
    );
    let painter = ui.painter();
    painter.add(shaded_fill(body, radii, fill, shaded, ppp));
    painter.add(rim(&rounded_each(body, radii, ppp), tones, pixel_of(ui)));
    ring
}

/// The shading the game lays over its boxes (`Grid9Black8`), as the Civilopedia's cards wear it:
/// a thin sheen along the top, the lower half sinking darker, and a faint blue light thrown back
/// along the bottom. Each stop is a depth into the box inside its rim, in points from the top or
/// as a share of the height, the colour, and its opacity over the fill.
fn shade_stops(height: f32) -> [(f32, [u8; 3], f32); 7] {
    [
        (0.0, [255, 255, 255], 0.096),
        (3.0, [255, 255, 255], 0.03),
        (6.0, [0, 0, 0], 0.0),
        (0.3 * height, [0, 0, 0], 0.0),
        (0.78 * height, [0, 0, 0], 0.24),
        (height - 5.0, [0, 0, 0], 0.24),
        (height, [70, 140, 220], 0.12),
    ]
}

/// The shading `depth` points into a box `height` tall, over `fill`: its stops blended as a CSS
/// gradient blends them, each no higher than the one before.
fn shaded_tone(fill: Color32, depth: f32, height: f32) -> Color32 {
    let mut stops = shade_stops(height);
    for k in 1..stops.len() {
        stops[k].0 = stops[k].0.max(stops[k - 1].0);
    }
    // Each stop's colour premultiplied by its opacity, so a fade to clear does not darken.
    let premultiplied =
        |(_, rgb, alpha): (f32, [u8; 3], f32)| (rgb.map(|c| f32::from(c) * alpha), alpha);
    let (colour, alpha) = match stops.iter().position(|stop| depth < stop.0) {
        None => premultiplied(stops[stops.len() - 1]),
        Some(0) => premultiplied(stops[0]),
        Some(next) => {
            let (a, b) = (stops[next - 1], stops[next]);
            let t = ((depth - a.0) / (b.0 - a.0).max(f32::EPSILON)).clamp(0.0, 1.0);
            let ((from, from_alpha), (to, to_alpha)) = (premultiplied(a), premultiplied(b));
            (
                [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * t),
                from_alpha + (to_alpha - from_alpha) * t,
            )
        }
    };
    let over = |base: u8, k: usize| (f32::from(base) * (1.0 - alpha) + colour[k]).round() as u8;
    Color32::from_rgb(over(fill.r(), 0), over(fill.g(), 1), over(fill.b(), 2))
}

/// A box's fill, running under its rim as [`filled`]'s does, with each corner rounded to its
/// own radius and, if `shaded`, the game's shading over it. Built as strips across the box, a
/// strip's edges at every stop of the shading and every pixel through the rounded corners, each
/// edge in its depth's tone, so the shading is exact and the corners round.
fn shaded_fill(body: Rect, radii: [f32; 4], fill: Color32, shaded: bool, ppp: f32) -> Shape {
    let inset = RIM - 0.5;
    let inner = body.shrink(inset);
    let radii = radii.map(|radius| (radius - inset).max(0.0));
    let padding = body.shrink(RIM);
    let pixel = 1.0 / ppp;
    let mut heights = vec![inner.top(), inner.bottom()];
    if shaded {
        heights.extend(
            shade_stops(padding.height())
                .iter()
                .map(|stop| padding.top() + stop.0),
        );
    }
    let corner = radii.iter().copied().fold(0.0, f32::max);
    let mut y = inner.top();
    while y < inner.top() + corner {
        heights.extend([y, inner.bottom() - (y - inner.top())]);
        y += pixel;
    }
    heights.retain(|y| (inner.top()..=inner.bottom()).contains(y));
    heights.sort_by(f32::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-3);

    // How far a side is drawn in at `y` by its top and bottom corners.
    let indent = |y: f32, top: f32, bottom: f32| {
        let (from_top, from_bottom) = (y - inner.top(), inner.bottom() - y);
        let cut = |radius: f32, from: f32| {
            let d = radius - from;
            radius - (radius * radius - d * d).max(0.0).sqrt()
        };
        if from_top < top {
            cut(top, from_top)
        } else if from_bottom < bottom {
            cut(bottom, from_bottom)
        } else {
            0.0
        }
    };
    let mut mesh = egui::Mesh::default();
    for (k, &y) in heights.iter().enumerate() {
        let tone = if shaded {
            shaded_tone(fill, y - padding.top(), padding.height())
        } else {
            fill
        };
        mesh.colored_vertex(pos2(inner.left() + indent(y, radii[0], radii[3]), y), tone);
        mesh.colored_vertex(pos2(inner.right() - indent(y, radii[1], radii[2]), y), tone);
        if k > 0 {
            let (a, b, c, d) = (
                2 * k as u32 - 2,
                2 * k as u32 - 1,
                2 * k as u32,
                2 * k as u32 + 1,
            );
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Shape::mesh(mesh)
}

/// A card's words: its name a gap after the ring, centred on the card's height, in `ink`, and
/// its note after the name on the same baseline, in Parchment dim.
fn card_words(
    ui: &egui::Ui,
    ring: Rect,
    label: &Arc<egui::Galley>,
    note: Option<&Arc<egui::Galley>>,
    ink: Color32,
) {
    let painter = ui.painter();
    let at = pos2(
        ring.right() + CARD_GAP,
        ring.center().y - label.size().y / 2.0,
    )
    .round_to_pixels(ui.ctx().pixels_per_point());
    painter.galley_with_override_text_color(at, label.clone(), ink);
    if let Some(note) = note {
        let baseline = |galley: &egui::Galley| {
            galley
                .rows
                .first()
                .and_then(|row| row.row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
                .unwrap_or(galley.size().y * 0.8)
        };
        painter.galley_with_override_text_color(
            pos2(
                at.x + label.size().x + CARD_GAP,
                at.y + baseline(label) - baseline(note),
            )
            .round_to_pixels(ui.ctx().pixels_per_point()),
            note.clone(),
            theme::PARCHMENT_DIM,
        );
    }
}

// ── The emblem ───────────────────────────────────────────────────────────────

/// `IconFrame64` in its own pixels: its size; its ring's centre and outer radius, as the
/// Civilopedia measures them (`card_ring`), where a card's box meets the ring's tangents; and
/// the centre and radius of its black hole, where the glass goes.
const FRAME_SIZE: f32 = 64.0;
const RING_CENTRE: egui::Vec2 = vec2(31.84, 31.72);
const RING_RADIUS: f32 = 25.73;
const HOLE_CENTRE: egui::Vec2 = vec2(32.01, 31.97);
const HOLE_RADIUS: f32 = 22.0;
/// `45x45BaseFrame` in its own pixels: its size, and its glass's centre and the radius out to
/// which it is still glass, short of the dark line where its gold begins.
const DISC_SIZE: f32 = 45.0;
const DISC_CENTRE: egui::Vec2 = vec2(22.56, 22.41);
const DISC_RADIUS: f32 = 17.0;

/// An emblem in `ring`, the square of a card's ring: the game's frame for its 64 px icons,
/// drawn `brightness` bright, the glass of the game's bare round button filling the frame's
/// hole, and `lines` engraved on the glass, centred on it. Without the game's art, the frame and
/// the glass are drawn in code to the same measure.
fn emblem(ui: &egui::Ui, ring: Rect, brightness: f32, lines: &[&str]) {
    let painter = ui.painter();
    let pixel = pixel_of(ui);
    // One of the frame's pixels, in points.
    let k = ring.width() / (2.0 * RING_RADIUS);
    let centre = ring.center();
    let hole_centre = centre + (HOLE_CENTRE - RING_CENTRE) * k;
    let hole = HOLE_RADIUS * k;
    let shade = Color32::from_gray((255.0 * brightness).round() as u8);
    if let Some([frame, glass]) = art(ui.ctx()).and_then(|art| art.emblem) {
        painter.image(
            frame.id(),
            Rect::from_min_size(centre - RING_CENTRE * k, egui::Vec2::splat(FRAME_SIZE * k)),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            shade,
        );
        painter.add(glass_disc(glass.id(), hole_centre, hole, pixel));
    } else {
        painter.add(drawn_ring(centre, RING_RADIUS * k, hole, shade, pixel));
        painter.add(drawn_glass(hole_centre, hole, pixel));
    }
    engrave(ui, hole_centre, hole, lines);
}

/// [`emblem`] with a picture laid over it instead of words, after the ring and on top of it
/// (`placement`). Drawn `brightness` bright, the frame and the picture alike.
fn picture_emblem(
    ui: &egui::Ui,
    ring: Rect,
    brightness: f32,
    picture: egui::TextureId,
    placement: Placement,
) {
    emblem(ui, ring, brightness, &[]);
    let k = ring.width() / (2.0 * RING_RADIUS);
    let hole_centre = ring.center() + (HOLE_CENTRE - RING_CENTRE) * k;
    let hole = HOLE_RADIUS * k;
    let shade = Color32::from_gray((255.0 * brightness.clamp(0.0, 1.0)).round() as u8);
    match placement {
        Placement::Over { corners, centre } => {
            let side = hole / corners;
            ui.painter().image(
                picture,
                Rect::from_center_size(hole_centre - centre * side, egui::Vec2::splat(side)),
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                shade,
            );
        }
        Placement::Medallion { share, over_hole } => {
            ui.painter().add(picture_disc(
                picture,
                hole_centre,
                hole * over_hole,
                share,
                pixel_of(ui),
                shade,
            ));
        }
    }
}

/// The middle `share` of `picture`'s width, as a disc laid over a hole of `radius` at `centre`, feathered half a
/// pixel either side of the edge, as [`glass_disc`] lays the glass.
fn picture_disc(
    texture: egui::TextureId,
    centre: Pos2,
    radius: f32,
    share: f32,
    pixel: f32,
    shade: Color32,
) -> Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    let uv = |offset: egui::Vec2| pos2(0.5, 0.5) + offset * share / (2.0 * radius);
    let vertex = |offset: egui::Vec2, color: Color32| egui::epaint::Vertex {
        pos: centre + offset,
        uv: uv(offset),
        color,
    };
    mesh.vertices.push(vertex(egui::Vec2::ZERO, shade));
    let around = 72;
    for step in 0..around {
        let angle = std::f32::consts::TAU * step as f32 / around as f32;
        let direction = vec2(angle.cos(), angle.sin());
        mesh.vertices
            .push(vertex(direction * (radius - pixel / 2.0), shade));
        mesh.vertices.push(vertex(
            direction * (radius + pixel / 2.0),
            Color32::TRANSPARENT,
        ));
    }
    for step in 0..around {
        let next = (step + 1) % around;
        let (inner, outer) = (1 + 2 * step, 2 + 2 * step);
        let (inner_next, outer_next) = (1 + 2 * next, 2 + 2 * next);
        mesh.add_triangle(0, inner, inner_next);
        mesh.add_triangle(inner, outer, outer_next);
        mesh.add_triangle(inner, outer_next, inner_next);
    }
    Shape::mesh(mesh)
}

/// The bare button's glass laid in a hole of `radius` at `centre`: its glass out to
/// [`DISC_RADIUS`], stretched to the hole, with half a pixel's feather either side of the edge.
/// Sampled once, at the size it is drawn.
fn glass_disc(texture: egui::TextureId, centre: Pos2, radius: f32, pixel: f32) -> Shape {
    let mut mesh = egui::Mesh::with_texture(texture);
    let uv = |offset: egui::Vec2| {
        ((DISC_CENTRE + offset * (DISC_RADIUS / radius)) / DISC_SIZE).to_pos2()
    };
    let vertex = |offset: egui::Vec2, color: Color32| egui::epaint::Vertex {
        pos: centre + offset,
        uv: uv(offset),
        color,
    };
    mesh.vertices.push(vertex(egui::Vec2::ZERO, Color32::WHITE));
    let around = 72;
    for step in 0..around {
        let angle = std::f32::consts::TAU * step as f32 / around as f32;
        let direction = vec2(angle.cos(), angle.sin());
        mesh.vertices
            .push(vertex(direction * (radius - pixel / 2.0), Color32::WHITE));
        mesh.vertices.push(vertex(
            direction * (radius + pixel / 2.0),
            Color32::TRANSPARENT,
        ));
    }
    for step in 0..around {
        let next = (step + 1) % around;
        let (inner, outer) = (1 + 2 * step, 2 + 2 * step);
        let (inner_next, outer_next) = (1 + 2 * next, 2 + 2 * next);
        mesh.add_triangle(0, inner, inner_next);
        mesh.add_triangle(inner, outer, outer_next);
        mesh.add_triangle(inner, outer_next, inner_next);
    }
    Shape::mesh(mesh)
}

/// `IconFrame64`'s gold as it runs round the ring, lit from above: near white at the top, gold
/// down the sides, bronze at the foot.
const RING_TOP: Color32 = Color32::from_rgb(0xFF, 0xFD, 0xF3);
const RING_SIDE: Color32 = Color32::from_rgb(0xD6, 0xBE, 0x8E);
const RING_FOOT: Color32 = Color32::from_rgb(0x9A, 0x7E, 0x48);

/// A ring of `IconFrame64`'s measure drawn in code, for when the game's art is not to hand: a
/// band of gold from the hole out to `outer`, brightest across its middle, shaded by `shade`,
/// with a pixel's feather outside and the hole's black inside.
fn drawn_ring(centre: Pos2, outer: f32, hole: f32, shade: Color32, pixel: f32) -> Shape {
    let lit = |colour: Color32| {
        Color32::from_rgb(
            (u16::from(colour.r()) * u16::from(shade.r()) / 255) as u8,
            (u16::from(colour.g()) * u16::from(shade.g()) / 255) as u8,
            (u16::from(colour.b()) * u16::from(shade.b()) / 255) as u8,
        )
    };
    let gold = |at: Pos2, across: f32| {
        let down = ((at.y - centre.y) / outer).clamp(-1.0, 1.0);
        let tone = if down < 0.0 {
            lerp(RING_SIDE, RING_TOP, (-down).powf(1.5))
        } else {
            lerp(RING_SIDE, RING_FOOT, down.powf(1.2))
        };
        // Rounded metal: full at the crest, a fifth darker at either edge.
        let crest = 1.0 - 0.2 * ((across - 0.45) / 0.55).abs().min(1.0).powi(2);
        lit(lerp(Color32::BLACK, tone, crest))
    };
    let bands: [(f32, f32, BandTone<'_>); 3] = [
        (hole - pixel, hole, &|_, _| Color32::BLACK),
        (hole, outer, &|at, r| gold(at, (r - hole) / (outer - hole))),
        (outer, outer + pixel, &|at, r| {
            if r > outer {
                Color32::TRANSPARENT
            } else {
                gold(at, 1.0)
            }
        }),
    ];
    let mut mesh = egui::Mesh::default();
    for (inner, outer, tone) in bands {
        ring_band(&mut mesh, centre, inner, outer, tone);
    }
    Shape::mesh(mesh)
}

/// The glass of `45x45BaseFrame`, drawn in code to fill a hole of `radius` at `centre`: grey
/// gloss under the top, near black across the middle, deepening to blue toward the foot, and
/// darker toward the rim, most on the left.
fn drawn_glass(centre: Pos2, radius: f32, pixel: f32) -> Shape {
    let tone = |at: Pos2, _: f32| drawn_glass_tone(at, centre, radius);
    let mut mesh = egui::Mesh::default();
    let rings = 12;
    for ring in 0..rings {
        let (inner, outer) = (
            radius * ring as f32 / rings as f32,
            radius * (ring + 1) as f32 / rings as f32,
        );
        ring_band(&mut mesh, centre, inner, outer, &tone);
    }
    ring_band(&mut mesh, centre, radius, radius + pixel / 2.0, &|at, r| {
        if r > radius {
            Color32::TRANSPARENT
        } else {
            tone(at, r)
        }
    });
    Shape::mesh(mesh)
}

/// A colour for each point of a band round a centre, given the point and its distance out.
type BandTone<'a> = &'a dyn Fn(Pos2, f32) -> Color32;

/// Down the glass's middle, top to foot, as `45x45BaseFrame` has it: at each height, as a share
/// of the radius from the centre, its tone.
const GLASS_DOWN: [(f32, Color32); 9] = [
    (-1.0, Color32::from_rgb(0x80, 0x80, 0x80)),
    (-0.85, Color32::from_rgb(0x6C, 0x6C, 0x6C)),
    (-0.61, Color32::from_rgb(0x4C, 0x4C, 0x4C)),
    (-0.38, Color32::from_rgb(0x31, 0x31, 0x33)),
    (-0.14, Color32::from_rgb(0x17, 0x1A, 0x23)),
    (0.0, Color32::from_rgb(0x0C, 0x12, 0x22)),
    (0.33, Color32::from_rgb(0x00, 0x08, 0x24)),
    (0.68, Color32::from_rgb(0x00, 0x0E, 0x3C)),
    (1.0, Color32::from_rgb(0x00, 0x18, 0x66)),
];

/// The drawn glass's tone at `at`, on glass of `radius` at `centre`: its middle's tone at that
/// height, darkened toward the rim, most on the left.
fn drawn_glass_tone(at: Pos2, centre: Pos2, radius: f32) -> Color32 {
    let (x, y) = ((at.x - centre.x) / radius, (at.y - centre.y) / radius);
    let colour =
        GLASS_DOWN
            .windows(2)
            .find(|pair| y <= pair[1].0)
            .map_or(GLASS_DOWN[8].1, |pair| {
                lerp(
                    pair[0].1,
                    pair[1].1,
                    ((y - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0),
                )
            });
    let reach = (x * x + y * y).sqrt();
    let rim = ((reach - 0.75) / 0.25).clamp(0.0, 1.0) * (0.55 - 0.35 * x);
    lerp(colour, Color32::BLACK, rim.clamp(0.0, 1.0))
}

/// The Civilopedia logo's hexagonal badge (`civpedia-logo.svg`, its `badge` layer), in its own
/// units: a pointy-top hexagon 52.464 from centre to point, of which the enamel inside its
/// frame is this share.
const BADGE_ENAMEL_SHARE: f32 = 0.894_34;
/// The enamel, a gradient corner to corner of the badge's box (`s1-enamel`).
const BADGE_ENAMEL: [(f32, u32); 4] = [
    (0.0, 0x000000),
    (0.4, 0x000720),
    (0.75, 0x001043),
    (1.0, 0x001964),
];
/// The reflection over it (`s1-enamel-light`): a radial light from (26, 13) of the badge's box
/// (10.565, -0.464 to 101.435, 104.464; centre 56, 52), radius 85, turned 35° anticlockwise
/// and squashed to 0.78 across - each stop its colour and opacity.
const BADGE_LIGHT: [(f32, u32, f32); 6] = [
    (0.0, 0xA8A8A8, 0.5225),
    (0.18, 0x868686, 0.5115),
    (0.42, 0x565656, 0.44),
    (0.64, 0x2A2D33, 0.319),
    (0.87, 0x121622, 0.055),
    (1.0, 0x001043, 0.0),
];

fn hex_rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The badge's enamel and light at `at`, in the badge's own units.
fn badge_enamel(at: egui::Vec2) -> Color32 {
    let (left, top, width, height) = (10.565, -0.464, 90.870, 104.928);
    let along = ((at.x - left) / width + (at.y - top) / height) / 2.0;
    let colour = BADGE_ENAMEL
        .windows(2)
        .find(|pair| along <= pair[1].0)
        .map_or(hex_rgb(BADGE_ENAMEL[3].1), |pair| {
            lerp(
                hex_rgb(pair[0].1),
                hex_rgb(pair[1].1),
                ((along - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0),
            )
        });
    // Into the light's own frame: undo its turn, then its squash.
    let d = at - vec2(26.0, 13.0);
    let (sin, cos) = 35.0_f32.to_radians().sin_cos();
    let turned = vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
    let reach = vec2(turned.x, turned.y / 0.78).length() / 85.0;
    let (light, opacity) = BADGE_LIGHT
        .windows(2)
        .find(|pair| reach <= pair[1].0)
        .map_or((hex_rgb(BADGE_LIGHT[5].1), 0.0), |pair| {
            let t = ((reach - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0);
            (
                lerp(hex_rgb(pair[0].1), hex_rgb(pair[1].1), t),
                pair[0].2 + (pair[1].2 - pair[0].2) * t,
            )
        });
    lerp(colour, light, opacity)
}

/// The Civilopedia logo's enamel with its reflection, as a hexagon `radius` from centre to
/// point at `centre`: the logo's own, drawn to that size.
fn logo_enamel(centre: Pos2, radius: f32) -> Shape {
    let unit = radius / BADGE_ENAMEL_SHARE / 52.464;
    let to_badge = |at: Pos2| (at - centre) / unit + vec2(56.0, 52.0);
    // The enamel: nested hexagons, each side cut in eight, every point its own tone.
    let inner = hexagon(centre, radius);
    let mut mesh = egui::Mesh::default();
    let (steps, cuts) = (10u32, 8u32);
    let around = 6 * cuts;
    for step in 0..=steps {
        let scale = step as f32 / steps as f32;
        for side in 0..6 {
            let (from, to) = (inner[side], inner[(side + 1) % 6]);
            for cut in 0..cuts {
                let along = from + (to - from) * (cut as f32 / cuts as f32);
                let at = centre + (along - centre) * scale;
                mesh.colored_vertex(at, badge_enamel(to_badge(at)));
            }
        }
    }
    for step in 0..steps {
        for k in 0..around {
            let next = (k + 1) % around;
            let (a, b) = (step * around + k, step * around + next);
            let (c, d) = (a + around, b + around);
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Shape::mesh(mesh)
}

/// A band round `centre` from `inner` to `outer`, each of its points coloured by `tone`.
fn ring_band(mesh: &mut egui::Mesh, centre: Pos2, inner: f32, outer: f32, tone: BandTone<'_>) {
    let around = 72u32;
    let base = mesh.vertices.len() as u32;
    for step in 0..around {
        let angle = std::f32::consts::TAU * step as f32 / around as f32;
        for r in [inner, outer] {
            let at = centre + r * vec2(angle.cos(), angle.sin());
            mesh.colored_vertex(at, tone(at, r));
        }
    }
    for step in 0..around {
        let next = (step + 1) % around;
        let (a, b, c, d) = (
            base + 2 * step,
            base + 2 * step + 1,
            base + 2 * next,
            base + 2 * next + 1,
        );
        mesh.add_triangle(a, b, c);
        mesh.add_triangle(b, d, c);
    }
}

/// The engraved letters: cream at the top darkening to gold at the foot, at these heights down
/// a line's letters - the Civilopedia's link buttons' fill.
const ENGRAVING: [(f32, Color32); 4] = [
    (0.0, Color32::from_rgb(0xFE, 0xFE, 0xEC)),
    (0.5, Color32::from_rgb(0xEF, 0xEE, 0xD2)),
    (0.85, Color32::from_rgb(0xDC, 0xD9, 0xB4)),
    (1.0, Color32::from_rgb(0xC8, 0xBF, 0x94)),
];
/// How much of the glass the letters may cover: across, and down for one line or for all of
/// several, as shares of the glass's radius. The Civilopedia's logos span about seven tenths of
/// the disc.
const ENGRAVING_ACROSS: f32 = 1.38;
const ENGRAVING_DOWN: f32 = 0.84;
const ENGRAVING_DOWN_LINES: f32 = 1.12;

/// `lines` engraved on the glass of `radius` at `centre`, as the Civilopedia engraves its link
/// buttons' logos: each line as large as fits its share of the glass, the block centred on its
/// ink; a soft dark shadow cast down and a little right, then the letters in the engraving's
/// gradient, drawn once in the font's own weight.
fn engrave(ui: &egui::Ui, centre: Pos2, radius: f32, lines: &[&str]) {
    if lines.is_empty() {
        return;
    }
    let painter = ui.painter();
    let ppp = ui.ctx().pixels_per_point();
    let galley = |text: &str, size: f32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat {
                font_id: egui::FontId::proportional(size),
                color: Color32::WHITE,
                ..Default::default()
            },
        );
        job.wrap.max_width = f32::INFINITY;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    // The first of several lines takes the larger share of the height.
    let (down, first_share) = if lines.len() > 1 {
        (ENGRAVING_DOWN_LINES, 0.56)
    } else {
        (ENGRAVING_DOWN, 1.0)
    };
    let gap = radius * 0.12;
    let room = vec2(
        radius * ENGRAVING_ACROSS,
        radius * down - gap * (lines.len() - 1) as f32,
    );
    let mut laid: Vec<(Arc<egui::Galley>, Rect)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let share = if index == 0 {
            first_share
        } else {
            (1.0 - first_share) / (lines.len() - 1) as f32
        };
        let probe = ink_of(&galley(line, 20.0));
        let size =
            20.0 * (room.x / probe.width().max(1.0)).min(room.y * share / probe.height().max(1.0));
        let line = galley(line, size.max(6.0));
        let ink = ink_of(&line);
        laid.push((line, ink));
    }
    let total =
        laid.iter().map(|(_, ink)| ink.height()).sum::<f32>() + gap * (laid.len() - 1) as f32;
    let mut top = centre.y - total / 2.0;
    // The shadow, in the glass's own pixels as the Civilopedia's filter has it: cast 0.45 right
    // and 0.9 down, blurred 0.7, at eight tenths black. Drawn as a few soft copies.
    let unit = radius / DISC_RADIUS;
    let cast = vec2(0.45, 0.9) * unit;
    let spread = 0.7 * unit;
    for (line, ink) in laid {
        let at = pos2(centre.x - ink.center().x, top - ink.top()).round_to_pixels(ppp);
        top += ink.height() + gap;
        painter.galley_with_override_text_color(
            at + cast,
            line.clone(),
            Color32::from_black_alpha(115),
        );
        for step in 0..6 {
            let angle = std::f32::consts::TAU * step as f32 / 6.0;
            painter.galley_with_override_text_color(
                at + cast + spread * vec2(angle.cos(), angle.sin()),
                line.clone(),
                Color32::from_black_alpha(30),
            );
        }
        painter.galley(at, graded(&line, ink), Color32::WHITE);
    }
}

/// `galley` with its letters coloured down `ink`, the box its letters cover, in the engraving's
/// gradient: each glyph cut across at the gradient's stops, so the tone between two cuts is the
/// gradient's own, and each cut in its height's tone.
fn graded(galley: &Arc<egui::Galley>, ink: Rect) -> Arc<egui::Galley> {
    let tone = |y: f32| {
        let t = ((y - ink.top()) / ink.height().max(f32::EPSILON)).clamp(0.0, 1.0);
        ENGRAVING
            .windows(2)
            .find(|pair| t <= pair[1].0)
            .map_or(ENGRAVING[3].1, |pair| {
                lerp(
                    pair[0].1,
                    pair[1].1,
                    (t - pair[0].0) / (pair[1].0 - pair[0].0),
                )
            })
    };
    let mut graded = (**galley).clone();
    let (mut vertices, mut indices) = (0, 0);
    for placed in &mut graded.rows {
        let mut row = (*placed.row).clone();
        let source = std::mem::take(&mut row.visuals.mesh);
        let mut mesh = egui::Mesh::with_texture(source.texture_id);
        for quad in source.vertices[row.visuals.glyph_vertex_range.clone()].chunks_exact(4) {
            let [left_top, right_top, left_bottom, right_bottom] =
                [quad[0], quad[1], quad[2], quad[3]];
            let (top, bottom) = (left_top.pos.y, left_bottom.pos.y);
            let mut cuts = vec![top, bottom];
            cuts.extend(
                ENGRAVING
                    .iter()
                    .map(|(t, _)| ink.top() + t * ink.height() - placed.pos.y)
                    .filter(|y| *y > top && *y < bottom),
            );
            cuts.sort_by(f32::total_cmp);
            let mut previous: Option<u32> = None;
            for y in cuts {
                let t = (y - top) / (bottom - top).max(f32::EPSILON);
                let colour = tone(placed.pos.y + y);
                let first = mesh.vertices.len() as u32;
                for (upper, lower) in [(left_top, left_bottom), (right_top, right_bottom)] {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: upper.pos + (lower.pos - upper.pos) * t,
                        uv: upper.uv + (lower.uv - upper.uv) * t,
                        color: colour,
                    });
                }
                if let Some(above) = previous {
                    mesh.add_triangle(above, above + 1, first);
                    mesh.add_triangle(first, above + 1, first + 1);
                }
                previous = Some(first);
            }
        }
        row.visuals.glyph_index_start = 0;
        row.visuals.glyph_vertex_range = 0..mesh.vertices.len();
        vertices += mesh.vertices.len();
        indices += mesh.indices.len();
        row.visuals.mesh = mesh;
        placed.row = Arc::new(row);
    }
    graded.num_vertices = vertices;
    graded.num_indices = indices;
    Arc::new(graded)
}

/// Where a galley's letters actually put ink, relative to its top left: the union of its
/// glyphs' rectangles, rather than its line's.
fn ink_of(galley: &egui::Galley) -> Rect {
    let mut ink = Rect::NOTHING;
    for row in &galley.rows {
        for glyph in &row.row.glyphs {
            let min = row.pos + glyph.pos.to_vec2() + glyph.uv_rect.offset;
            ink = ink.union(Rect::from_min_size(min, glyph.uv_rect.size));
        }
    }
    if ink.is_positive() {
        ink
    } else {
        Rect::from_min_size(Pos2::ZERO, galley.size())
    }
}

#[cfg(test)]
mod tests {
    use super::{MEDAL_RADIUS, RayBlock, RayReach, TRACERY_EDGE_SPEED, ray_mesh};
    use egui::{Color32, Rect, pos2};

    /// The tracery's lines end at the panel's rim, on the page as large as the window's own:
    /// its insides begin when the longest edge has arrived, so an edge running on out of sight
    /// is a pause with nothing to see - a second of it, before this.
    #[test]
    fn a_rays_lines_end_at_the_panels_rim() {
        let bounds = Rect::from_min_max(pos2(30.0, 58.0), pos2(870.0, 834.0));
        let origin = pos2(450.0, 164.0);
        let sun = RayBlock::disc(origin, MEDAL_RADIUS);
        // Nothing in the way of any ray, and all of them fully grown.
        let mut reach = RayReach::default();
        let (_, rays) = ray_mesh(origin, &sun, bounds, &[], Color32::WHITE, 1.0, 1e4, &mut reach);
        assert!(!rays.is_empty());
        for ray in &rays {
            for angle in [ray.from, ray.to] {
                let (_, far) = ray.span(angle);
                let end = origin + far * egui::vec2(angle.sin(), -angle.cos());
                // At the rim, short of it by nothing and past it by no more than a line's width.
                assert!(bounds.expand(2.1).contains(end), "{angle}: past the rim, at {end:?}");
                assert!(!bounds.contains(end), "{angle}: short of the rim, at {end:?}");
            }
        }
    }

    /// A slice the page opens room for grows into it at the rays' speed, one frame after
    /// another; one that something comes in front of stops at it at once; and a frame laid out
    /// twice grows once (owner, 2026-12-06: the rays "grow from the previous tip to the new
    /// location", not appear there).
    #[test]
    fn a_ray_grows_into_new_room_and_stops_at_once_at_what_comes_in_its_way() {
        let mut reach = RayReach::default();
        let frame = |reach: &mut RayReach, number: u64, time: f64, room: f32| {
            reach.begin(number, time);
            let shown = reach.limit(0, 0.1, room);
            reach.note(0, 0.1, shown);
            shown
        };
        assert_eq!(frame(&mut reach, 1, 0.0, 100.0), 100.0, "a ray never seen has its room");
        // Text above it goes: 200 more of room. A tenth of a second later, a tenth of the way.
        let step = TRACERY_EDGE_SPEED * 0.1;
        let shown = frame(&mut reach, 2, 0.1, 300.0);
        assert!((shown - (100.0 + step)).abs() < 0.01, "{shown}");
        // The same frame laid out again: no further.
        let again = frame(&mut reach, 2, 0.1, 300.0);
        assert!((again - shown).abs() < 0.01, "{again}");
        assert!(reach.growing);
        // Grown all the way in time, then no further than its room.
        assert_eq!(frame(&mut reach, 3, 2.0, 300.0), 300.0);
        assert!(!reach.growing);
        // Something comes in its way: it stops there in the same frame.
        assert_eq!(frame(&mut reach, 4, 2.01, 50.0), 50.0);
    }
}
