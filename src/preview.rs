use crate::{
    pixels::{self, Mark},
    room::{Gesture, Layers, Layout, NAMES, Player, Room, cursor_color},
};
use image::{RgbaImage, imageops};
use pulse_ui::{Latest, Palette, egui::*};
use std::{
    sync::{Arc, mpsc},
    thread,
};

struct Patch {
    origin: [usize; 2],
    image: ColorImage,
}

// Undo and redo can expose older ink at a crossing. Rebuild that rectangle from the
// unmodified picture and all surviving overlapping layers, in their original order.
fn redraw(base: &RgbaImage, old: &Layers, new: &Layers) -> Patch {
    let start = old
        .iter()
        .zip(new)
        .take_while(|(a, b)| a.id == b.id)
        .count();
    let suffix = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a.id == b.id)
        .count();
    let mut rect = Rect::NOTHING;
    for layer in old[start..old.len() - suffix]
        .iter()
        .chain(&new[start..new.len() - suffix])
    {
        rect = rect.union(layer.mark.bounds());
    }
    let x = (rect.left().floor() as u32).min(base.width() - 1);
    let y = (rect.top().floor() as u32).min(base.height() - 1);
    let w = (rect.right().ceil() as u32).min(base.width()) - x;
    let h = (rect.bottom().ceil() as u32).min(base.height()) - y;
    let mut patch = imageops::crop_imm(base, x, y, w, h).to_image();
    for layer in new {
        if layer.mark.bounds().intersects(rect) {
            layer.mark.render(&mut patch, pos2(x as f32, y as f32));
        }
    }
    Patch {
        origin: [x as usize, y as usize],
        image: pixels::texture(&patch),
    }
}

pub struct Preview {
    texture: TextureHandle,
    checker: TextureHandle,
    visible: Layers,
    pending: Option<Layers>,
    request: mpsc::Sender<Layers>,
    result: Arc<Latest<Patch>>,
}

impl Preview {
    pub fn new(ctx: &Context, base: Arc<RgbaImage>, image: ColorImage, layers: Layers) -> Self {
        let texture = ctx.load_texture("board", image, TextureOptions::LINEAR);
        let a = Color32::from_gray(230);
        let b = Color32::from_gray(204);
        let checker = ctx.load_texture(
            "transparency",
            ColorImage::new([2, 2], vec![a, b, b, a]),
            TextureOptions::NEAREST_REPEAT,
        );
        let result = Latest::new(ctx);
        let post = result.clone();
        let (request, jobs) = mpsc::channel::<Layers>();
        let mut old = layers.clone();
        thread::spawn(move || {
            while let Ok(new) = jobs.recv() {
                post.post(redraw(&base, &old, &new));
                old = new;
            }
        });
        Self {
            texture,
            checker,
            visible: layers,
            pending: None,
            request,
            result,
        }
    }

    fn update(&mut self, layers: &Layers) {
        if let Some(patch) = self.result.take() {
            self.texture
                .set_partial(patch.origin, patch.image, TextureOptions::LINEAR);
            self.visible = self
                .pending
                .take()
                .expect("patch belongs to the one pending request");
        }
        if self.pending.is_none()
            && !self
                .visible
                .iter()
                .map(|l| l.id)
                .eq(layers.iter().map(|l| l.id))
            && self.request.send(layers.clone()).is_ok()
        {
            self.pending = Some(layers.clone());
        }
    }

    pub fn show(&mut self, ui: &Ui, view: Rect, layout: &Layout, room: &Room, t: Palette) {
        self.update(&room.board.layers);
        let p = ui.painter_at(view);
        p.rect_filled(view, 10, t.panel);
        p.rect_stroke(view, 10, Stroke::new(1_f32, t.line), StrokeKind::Inside);
        p.image(
            self.checker.id(),
            layout.paper,
            Rect::from_min_size(Pos2::ZERO, layout.paper.size() / 20.),
            Color32::WHITE,
        );
        p.image(
            self.texture.id(),
            layout.paper,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        let p = p.with_clip_rect(layout.paper);
        if self.pending.is_some() {
            let last = self.visible.last().map_or(0, |l| l.id);
            let first = room.board.layers.partition_point(|l| l.id <= last);
            for layer in &room.board.layers[first..] {
                outline(&p, layout, &layer.mark);
            }
        }
        for (who, player) in room.players.iter().enumerate() {
            if let Some(Gesture::Ink(mark)) = &player.gesture {
                outline(&p, layout, mark);
            }
            if let Some(selection) = player.selection {
                let color = cursor_color(who);
                let rect = Rect::from_min_max(
                    layout.screen(selection.bounds.min),
                    layout.screen(selection.bounds.max),
                )
                .intersect(layout.paper);
                p.rect_filled(rect, 2, color.gamma_multiply(0.09));
                p.rect_stroke(
                    rect,
                    2,
                    Stroke::new(4_f32, Color32::WHITE),
                    StrokeKind::Inside,
                );
                p.rect_stroke(rect, 2, Stroke::new(2_f32, color), StrokeKind::Inside);
                let text = if let Some((_, owner)) = selection.layer {
                    format!("{} · Ink by {}", NAMES[who], NAMES[owner])
                } else {
                    format!(
                        "{} · {:.0} × {:.0} px",
                        NAMES[who],
                        selection.bounds.width(),
                        selection.bounds.height()
                    )
                };
                let at = pos2(
                    rect.left()
                        .min(layout.paper.right() - 148.)
                        .max(layout.paper.left()),
                    (rect.top() - 24.).max(layout.paper.top()),
                );
                let label = Rect::from_min_size(at, vec2(148., 24.));
                p.rect_filled(label, 4, Color32::from_black_alpha(212));
                p.text(
                    label.center(),
                    Align2::CENTER_CENTER,
                    text,
                    pulse_ui::bold(13.),
                    Color32::WHITE,
                );
            }
        }
    }
}

fn outline(p: &Painter, layout: &Layout, mark: &Mark) {
    let [r, g, b] = mark.rgb;
    let color = Color32::from_rgb(r, g, b);
    let width = (mark.width * layout.scale()).max(1.);
    if mark.shape == pixels::Shape::Pen && mark.points.len() > 1 {
        let points = mark
            .points
            .iter()
            .map(|point| layout.screen(point.into()))
            .collect();
        p.add(Shape::line(points, Stroke::new(width, color)));
    } else {
        mark.segments(|a, b| {
            let a = layout.screen(a);
            let b = layout.screen(b);
            p.line_segment([a, b], Stroke::new(width, color));
            p.circle_filled(a, width * 0.5, color);
            p.circle_filled(b, width * 0.5, color);
        });
    }
}

pub fn cursors(ctx: &Context, players: &[Player; 2]) {
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, "pointers".into()));
    for (who, player) in players.iter().enumerate() {
        if player.device.is_none() {
            continue;
        }
        let color = cursor_color(who);
        let center = player.cursor;
        if matches!(player.gesture, Some(Gesture::Point)) {
            p.circle_filled(center, 33., color.gamma_multiply(0.23));
            p.circle_stroke(center, 33., Stroke::new(3_f32, color));
        }
        let offset = if who == 0 {
            vec2(-15., -18.)
        } else {
            vec2(15., -18.)
        };
        p.line_segment(
            [center, center + offset],
            Stroke::new(5_f32, Color32::WHITE),
        );
        p.line_segment([center, center + offset], Stroke::new(3_f32, color));
        p.circle_filled(center, 5., Color32::WHITE);
        p.circle_filled(center, 3., color);
        let label = center + offset;
        p.circle_filled(label, 12., color);
        p.circle_stroke(label, 12., Stroke::new(1.5_f32, Color32::WHITE));
        p.text(
            label,
            Align2::CENTER_CENTER,
            NAMES[who],
            pulse_ui::bold(14.),
            Color32::WHITE,
        );
    }
}

#[test]
fn removing_a_crossing_rebuilds_the_preview_from_remaining_ink() {
    use crate::room::Layer;
    let base = RgbaImage::new(100, 90);
    let mut a = Mark::new(pixels::Shape::Pen, 7., [240, 40, 30], pos2(12., 45.));
    a.extend(pos2(65., 45.));
    let mut b = Mark::new(pixels::Shape::Pen, 3., [12, 106, 230], pos2(42., 10.));
    b.extend(pos2(42., 72.));
    let old = vec![
        Arc::new(Layer {
            id: 1,
            who: 0,
            mark: a,
        }),
        Arc::new(Layer {
            id: 2,
            who: 1,
            mark: b,
        }),
    ];
    let remaining = vec![old[1].clone()];
    let patch = redraw(&base, &old, &remaining);
    let mut expected = base;
    remaining[0].mark.render(&mut expected, Pos2::ZERO);
    let [x, y] = patch.origin;
    let [w, h] = patch.image.size;
    let actual = imageops::crop_imm(&expected, x as u32, y as u32, w as u32, h as u32).to_image();
    assert_eq!(patch.image, pixels::texture(&actual));
}
