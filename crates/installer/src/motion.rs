//! Motion: what a click changes on the page glides into place, and what was clicked stays put
//! (visual-language.md, *Motion*).
//!
//! Two pieces. [`block`] wraps a part of the page whose height can change - a fold's body, a
//! line that comes and goes, a sentence that is rewritten - and lets its height glide to the new
//! one, revealing what came in from the top with a gold hairline opening from the centre at its
//! edge. [`hold_clicked`] and [`after_page`] keep the control that was just clicked on the same
//! pixel while everything around it moves: the page is laid out, the control's new place read,
//! the scroll corrected, and laid out again before the frame is shown.

use egui::{Color32, Id, Pos2, Rect, Stroke, pos2, vec2};

use crate::theme;

/// How long a glide takes, in seconds: quick enough not to wait for, long enough to follow.
pub const GLIDE: f32 = 0.18;

/// The first frames lay the page out until it settles - text measured, lookups answered from
/// memory - and nothing in them glides: the page is simply there when the window opens.
const SETTLING_FRAMES: u64 = 8;

/// The most of the gap before a block that glides with it: the spacing between widgets, not
/// a gap made on purpose above it.
const LEAD_MOST: f32 = 12.0;

/// How long after a click its control is held in place: the glide, and a little after.
const HOLD: f64 = GLIDE as f64 + 0.15;

/// The frame's time, the same in every pass of it: a frame laid out twice must glide to the
/// same height both times, or the second pass cannot put a held control back exactly. The
/// window's clock is per frame already; a harness's may tick per pass.
fn frame_time(ctx: &egui::Context) -> f64 {
    let key = Id::new("civ5vp-motion-frame-time");
    let frame = ctx.cumulative_frame_nr();
    if let Some((at, time)) = ctx.data(|data| data.get_temp::<(u64, f64)>(key))
        && at == frame
    {
        return time;
    }
    let time = ctx.input(|input| input.time);
    ctx.data_mut(|data| data.insert_temp(key, (frame, time)));
    time
}

/// The glide's ease: fast out of the start, settling into place, as a panel sliding home.
pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// A block's height on its way from one value to another.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    to: f32,
    start: f64,
    /// Whether the block was open when this glide was set.
    open: bool,
}

impl Glide {
    fn progress(&self, now: f64) -> f32 {
        ((now - self.start) as f32 / GLIDE).clamp(0.0, 1.0)
    }

    fn at(&self, now: f64) -> f32 {
        self.from + (self.to - self.from) * ease(self.progress(now))
    }

    fn moving(&self, now: f64) -> bool {
        self.progress(now) < 1.0 && (self.to - self.from).abs() > 0.5
    }
}

/// A part of the page that glides open and shut: `open` false closes it to nothing, drawing
/// its contents while it closes. While it stays open it follows its contents' height exactly,
/// so blocks that glide inside it - [`morph`]s - are not chased by it. A fold's body. Returns
/// what `contents` returned while open; the first time it is seen it is simply there.
pub fn reveal<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    open: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    block(ui, id_salt, open, false, contents)
}

/// A part of the page whose height glides whenever it changes: a line that comes and goes, a
/// sentence rewritten, a list that grows. The innermost blocks; nothing that holds one.
pub fn morph<R: Default>(
    ui: &mut egui::Ui,
    id_salt: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    // Always open, so its contents always run.
    block(ui, id_salt, true, true, contents).unwrap_or_default()
}

fn block<R>(
    ui: &mut egui::Ui,
    id_salt: &str,
    open: bool,
    glide_changes: bool,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let id = ui.make_persistent_id(id_salt).with("glide");
    let ctx = ui.ctx().clone();
    let now = frame_time(&ctx);
    let known = ctx.data(|data| data.get_temp::<Glide>(id));
    let shown = known.map(|glide| glide.at(now));
    if !open && shown.is_none_or(|height| height <= 0.5) {
        ctx.data_mut(|data| {
            data.insert_temp(
                id,
                Glide {
                    from: 0.0,
                    to: 0.0,
                    start: now,
                    open,
                },
            );
        });
        return None;
    }
    let top_left = ui.cursor().min;
    let width = ui.available_width();
    // The gap between what is above and the block: the spacing after the widget before it.
    // A box whose last thing the block is ends at the block's bottom while it is there, and at
    // the widget before it once it is gone - so that gap glides with the block, or the box's
    // edge would jump by it as the block comes or goes (owner, 2026-12-06: "a cascade of tiny
    // little movements").
    let above = ui.min_rect().bottom();
    let lead = if above.is_finite() {
        (top_left.y - above).clamp(0.0, LEAD_MOST)
    } else {
        0.0
    };
    let ppp = ctx.pixels_per_point();
    let whole_pixels = |points: f32| (points * ppp).round() / ppp;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(Rect::from_min_size(top_left, vec2(width, f32::INFINITY)))
            .layout(*ui.layout()),
    );
    let moving = known.is_some_and(|glide| glide.moving(now));
    if let (Some(height), true) = (shown, moving || !open) {
        // Only what has glided in is drawn, and only it can be clicked.
        let clip = ui.clip_rect();
        child.set_clip_rect(clip.intersect(Rect::from_x_y_ranges(
            clip.x_range(),
            top_left.y..=top_left.y + height,
        )));
    }
    if let Some(glide) = known.filter(|glide| glide.moving(now) && glide.to > glide.from) {
        child.multiply_opacity(ease(glide.progress(now)));
    }
    let inner = contents(&mut child);
    // Exactly as far as the contents would have moved the page drawn straight onto it: to
    // where the child's cursor ended, its spacing after the last widget included.
    let natural = (child.cursor().top() - top_left.y).max(0.0);
    // Of which the spacing after the last widget: what holds the block ends at its last
    // widget's bottom, as it would without the block.
    // While it shuts with nothing left in it, the spacing it had: the block shrinks from the
    // height it was, its spacing included, not from that height plus the spacing again.
    let trailing_id = id.with("trailing");
    let trailing = if natural > 0.0 {
        let trailing =
            (natural - (child.min_rect().bottom() - top_left.y)).clamp(0.0, natural);
        ctx.data_mut(|data| data.insert_temp(trailing_id, trailing));
        trailing
    } else {
        ctx.data(|data| data.get_temp::<f32>(trailing_id)).unwrap_or(0.0)
    };
    let target = if open { natural } else { 0.0 };
    let glide = match known {
        None => Glide {
            from: target,
            to: target,
            start: now,
            open,
        },
        // The same height, give or take a fraction: on its way, it goes on; at rest, it takes
        // the height exactly, or it would stay a fraction of a pixel off for good.
        Some(glide) if (glide.to - target).abs() <= 0.5 && glide.moving(now) => {
            Glide { open, ..glide }
        }
        Some(glide) if (glide.to - target).abs() <= 0.5 => Glide {
            from: target,
            to: target,
            start: now,
            open,
        },
        Some(_) if ctx.cumulative_frame_nr() < SETTLING_FRAMES => Glide {
            from: target,
            to: target,
            start: now,
            open,
        },
        // Opened or shut, or - for a morph - changed at rest: a glide from where it is now.
        Some(glide) if glide.open != open || (glide_changes && !glide.moving(now)) => Glide {
            from: glide.at(now),
            to: target,
            start: now,
            open,
        },
        // Changed on its way: the same glide, to the new height, without starting over.
        Some(glide) if glide.moving(now) => Glide {
            to: target,
            open,
            ..glide
        },
        // A reveal at rest whose contents changed, or anything while the window opens: it
        // follows them.
        Some(_) => Glide {
            from: target,
            to: target,
            start: now,
            open,
        },
    };
    ctx.data_mut(|data| data.insert_temp(id, glide));
    // In whole pixels: all that is below moves by the same pixel at the same frame - a box's
    // edges and the words in it, which are put on whole pixels, alike.
    let height = whole_pixels(glide.at(now));
    if height > 0.0 {
        // The gap after the block glides with it: a line that comes and goes takes its spacing
        // with it rather than leaving it to snap. And so does the gap before it, where a box
        // ends at the block: what the block adds to the box's height runs from the widget
        // before it, in proportion to how far the block is in.
        let full = if open { natural } else { natural.max(glide.from) };
        let drawn_full = (full - trailing).max(0.0);
        let share = if full > 0.0 { (height / full).min(1.0) } else { 1.0 };
        let bottom = whole_pixels(top_left.y - lead + (lead + drawn_full) * share);
        let spacing = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = (top_left.y + height - bottom).max(0.0);
        ui.advance_cursor_after_rect(Rect::from_min_max(
            pos2(top_left.x, top_left.y - lead),
            pos2(top_left.x + width, bottom.max(top_left.y - lead)),
        ));
        ui.spacing_mut().item_spacing.y = spacing;
    }
    if glide.moving(now) {
        edge(
            ui,
            top_left.x,
            width,
            top_left.y + height,
            glide.progress(now),
        );
        ctx.request_repaint();
        // Something on the page moved this pass: a held control has to be put back.
        ctx.data_mut(|data| data.insert_temp(gliding_key(), true));
    }
    open.then_some(inner)
}

/// The gliding edge's flourish: a gold hairline opening from the centre to the block's width,
/// a small lozenge at its middle - the Art Deco rule of the panels' headings, drawn while it
/// moves and gone once it has settled.
fn edge(ui: &egui::Ui, left: f32, width: f32, y: f32, progress: f32) {
    let strength = (std::f32::consts::PI * progress).sin();
    if strength <= 0.01 {
        return;
    }
    let ink = |alpha: f32| {
        let gold = theme::GOLD;
        Color32::from_rgba_unmultiplied(gold.r(), gold.g(), gold.b(), (alpha * 255.0) as u8)
    };
    let painter = ui.painter();
    let centre = left + width / 2.0;
    let half = width / 2.0 * (0.25 + 0.75 * ease(progress));
    let y = y - 1.0;
    painter.line_segment(
        [Pos2::new(centre - half, y), Pos2::new(centre + half, y)],
        Stroke::new(1.0, ink(0.55 * strength)),
    );
    let r = 3.0;
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(centre, y - r),
            Pos2::new(centre + r, y),
            Pos2::new(centre, y + r),
            Pos2::new(centre - r, y),
        ],
        ink(0.8 * strength),
        Stroke::NONE,
    ));
}

/// The control last clicked, where it was on screen when it was clicked, and until when it is
/// held there.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    id: Id,
    y: f32,
    until: f64,
}

/// Room the page holds above and below its contents so that a held control can stay put when
/// the page above it, or below it, shrank by more than it can scroll.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slack {
    pub top: f32,
    pub bottom: f32,
}

fn gliding_key() -> Id {
    Id::new("civ5vp-motion-gliding")
}

fn anchor_key() -> Id {
    Id::new("civ5vp-motion-anchor")
}

fn slack_key() -> Id {
    Id::new("civ5vp-motion-slack")
}

fn page_key() -> Id {
    Id::new("civ5vp-motion-page")
}

/// What the page's scroll area showed last pass: its id, its content's height and its own.
#[derive(Clone, Copy, Debug)]
struct PageSize {
    scroll: Id,
    content: f32,
    view: f32,
}

/// Before the page's scroll area, every pass: note a click, and the scroll offset that puts the
/// control held since then back where it was, with the room above and below the page needs
/// for that. `None` leaves the offset to the scroll area.
pub fn hold_clicked(ctx: &egui::Context) -> (Option<f32>, Slack) {
    let now = frame_time(ctx);
    let mut slack = ctx.data(|data| data.get_temp::<Slack>(slack_key()).unwrap_or_default());
    // A dropdown's list is open: nothing on the page moves under it, and laying the frame out
    // again would shut it the moment it opened.
    if egui::Popup::is_any_open(ctx) {
        ctx.data_mut(|data| data.remove::<Anchor>(anchor_key()));
        return (None, slack);
    }
    // A click arrives in the first pass of its frame only; where its control was is the place
    // it was clicked at, read from the frame the player saw.
    if let Some(id) = ctx.interaction_snapshot(|snapshot| snapshot.clicked)
        && let Some(response) = ctx.read_response(id)
    {
        ctx.data_mut(|data| {
            data.insert_temp(
                anchor_key(),
                Anchor {
                    id,
                    y: response.rect.top(),
                    until: now + HOLD,
                },
            );
        });
        // The room below was for the last click; this one finds what it needs afresh.
        slack.bottom = 0.0;
    }
    let page = ctx.data(|data| data.get_temp::<PageSize>(page_key()));
    let mut offset = page
        .and_then(|page| egui::scroll_area::State::load(ctx, page.scroll))
        .map(|state| state.offset.y);
    let anchor = ctx.data(|data| data.get_temp::<Anchor>(anchor_key()));
    let mut wanted = None;
    match anchor {
        Some(anchor) if now <= anchor.until => {
            if let (Some(response), Some(current)) = (ctx.read_response(anchor.id), offset) {
                let moved = response.rect.top() - anchor.y;
                if moved.abs() > 0.01 {
                    let mut to = current + moved;
                    if to < 0.0 {
                        slack.top += -to;
                        to = 0.0;
                    }
                    if let Some(page) = page {
                        let end = (page.content - page.view).max(0.0);
                        if to > end {
                            slack.bottom += to - end;
                        }
                    }
                    wanted = Some(to);
                    offset = Some(to);
                    ctx.data_mut(|data| data.insert_temp(page_key().with("moved"), true));
                }
            }
        }
        Some(_) => ctx.data_mut(|data| data.remove::<Anchor>(anchor_key())),
        None => {}
    }
    // Room above the page is given back once it has been scrolled out of sight, all at once
    // and with the offset by as much: nothing on screen moves, and the wheel is never spent
    // on it.
    if let Some(current) = offset
        && slack.top > 0.0
        && current >= slack.top
        && anchor.is_none_or(|anchor| now > anchor.until)
    {
        wanted = Some(current - slack.top);
        slack.top = 0.0;
    }
    ctx.data_mut(|data| data.insert_temp(slack_key(), slack));
    (wanted, slack)
}

/// After the page's scroll area, every pass: remember its size, and while a clicked control is
/// held, have the frame laid out again - so the next pass reads where the control landed and
/// puts it back - until it no longer moves.
pub fn after_page(ctx: &egui::Context, scroll: Id, content: f32, view: f32) {
    // The page's height in the pass before, to tell whether this pass changed it.
    let before = ctx.data_mut(|data| {
        let before = data.get_temp::<PageSize>(page_key());
        data.insert_temp(
            page_key(),
            PageSize {
                scroll,
                content,
                view,
            },
        );
        before
    });
    // A dropdown opened this pass: another pass would shut it (see `hold_clicked`).
    if egui::Popup::is_any_open(ctx) {
        ctx.data_mut(|data| data.remove::<Anchor>(anchor_key()));
        return;
    }
    let held = ctx
        .data(|data| data.get_temp::<Anchor>(anchor_key()))
        .is_some();
    if !held {
        return;
    }
    let moved = ctx.data_mut(|data| {
        data.remove_temp::<bool>(page_key().with("moved"))
            .unwrap_or(false)
    });
    let gliding = ctx.data_mut(|data| data.remove_temp::<bool>(gliding_key()).unwrap_or(false));
    // The click's own frame changes the page after the control is drawn, and a glide changes it
    // every frame: then the control may have moved, and is put back in another pass. A still
    // page needs none.
    let clicked_now = ctx
        .interaction_snapshot(|snapshot| snapshot.clicked)
        .is_some();
    // A later pass can change the page too: the click's change laid out a pass after the click
    // was read - a button that comes above the control (owner, 2026-12-06: picking another
    // edition brought "Play what is installed", and the page jumped by its height and back).
    // Then the control moved, and the frame must not be shown before it is put back.
    let grew = before.is_some_and(|before| (before.content - content).abs() > 0.01);
    if (ctx.current_pass_index() == 0 && (gliding || clicked_now)) || moved || grew {
        ctx.request_discard("the clicked control is held in place");
    }
    ctx.request_repaint();
}
