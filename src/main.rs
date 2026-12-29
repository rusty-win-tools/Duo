#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod pixels;
mod preview;
mod project;
mod raw;
mod room;

#[cfg(test)]
mod tests;

use anyhow::Result;
use image::RgbaImage;
use preview::Preview;
use project::{Job, Kind, Picture, Report, Snapshot};
use pulse_ui::{Latest, Palette, Shell, eframe, egui::*};
use rfd::FileDialog;
use room::{Control, NAMES, Room, Tool, cursor_color};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

fn main() {
    pulse_ui::run("Duo", |cc, shell| Duo {
        shell,
        hwnd: pulse_ui::native::window(cc),
        page: 0,
        state: None,
        capture: None,
        speed: 1.,
        task: None,
        dialog: None,
        startup: true,
        exiting: false,
    });
}

struct Session {
    name: String,
    base: Arc<RgbaImage>,
    preview: Preview,
    room: Room,
}

impl Session {
    fn new(ctx: &Context, picture: Picture) -> Self {
        let preview = Preview::new(
            ctx,
            picture.base.clone(),
            picture.preview,
            picture.board.layers.clone(),
        );
        Self {
            name: picture.name,
            base: picture.base,
            preview,
            room: Room::new(picture.board),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            base: self.base.clone(),
            layers: self.room.board.layers.clone(),
        }
    }
}

struct Task {
    label: &'static str,
    result: Arc<Latest<Result<Report>>>,
}

struct Duo {
    shell: Shell,
    hwnd: isize,
    page: usize,
    state: Option<Session>,
    capture: Option<raw::Capture>,
    speed: f32,
    task: Option<Task>,
    dialog: Option<Dialog>,
    startup: bool,
    exiting: bool,
}

enum Action {
    Open,
    File(PathBuf),
    Blank(u32, u32),
    Save(Kind),
    Replace(Kind, PathBuf),
    Toggle,
    Close,
}

enum Dialog {
    Discard(Action),
    Replace(Kind, PathBuf),
    Error(String),
}

impl Duo {
    fn pause(&mut self, ctx: &Context) {
        self.capture = None;
        if let Some(state) = &mut self.state {
            state.room.pause();
        }
        ctx.request_repaint();
    }

    fn execute(&mut self, ctx: &Context, frame: &eframe::Frame, action: Action, confirmed: bool) {
        if matches!(action, Action::Toggle) {
            if self.capture.is_some() {
                self.pause(ctx);
            } else if let Some(state) = &mut self.state {
                match raw::Capture::start(self.hwnd, ctx) {
                    Ok(capture) => {
                        self.page = 0;
                        state.room.start();
                        self.capture = Some(capture);
                    }
                    Err(e) => {
                        self.dialog = Some(Dialog::Error(format!("Cannot start Raw Input: {e}")))
                    }
                }
                ctx.request_repaint();
            }
            return;
        }
        if self.capture.is_some() {
            if self
                .state
                .as_ref()
                .is_some_and(|s| s.room.players.iter().any(|p| p.gesture.is_some()))
            {
                self.shell
                    .notice("Release both mouse buttons before working with files.");
                return;
            }
            self.pause(ctx);
        }
        if !confirmed
            && matches!(
                action,
                Action::Open | Action::File(_) | Action::Blank(..) | Action::Close
            )
            && self.state.as_ref().is_some_and(|s| s.room.board.dirty())
        {
            self.dialog = Some(Dialog::Discard(action));
            return;
        }
        let job = match action {
            Action::Toggle => unreachable!(),
            Action::Open => Job::Open(FileDialog::new().set_parent(frame).add_filter(
                "Duo boards and images",
                &["duo", "png", "jpg", "jpeg", "bmp", "webp"],
            )),
            Action::File(path) => Job::File(path),
            Action::Blank(w, h) => Job::Blank(w, h),
            Action::Save(kind) => {
                let Some(state) = &self.state else { return };
                let stem = Path::new(&state.name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let (title, filter, suffix) = match kind {
                    Kind::Project => ("Save editable board", "Duo project", ""),
                    Kind::Png => ("Export flattened PNG", "PNG image", "-review"),
                };
                let ext = kind.extension();
                let dialog = FileDialog::new()
                    .set_parent(frame)
                    .set_title(title)
                    .add_filter(filter, &[ext])
                    .set_file_name(format!("{stem}{suffix}.{ext}"));
                Job::Save(kind, state.snapshot(), dialog)
            }
            Action::Replace(kind, path) => {
                let Some(state) = &self.state else { return };
                Job::Replace(kind, state.snapshot(), path)
            }
            Action::Close => {
                self.exiting = true;
                return ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        };
        let limit = ctx.input(|i| i.max_texture_side as u32);
        let result = Latest::new(ctx);
        let out = result.clone();
        let label = job.label();
        thread::spawn(move || {
            let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run(limit)))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("The file operation was interrupted.")));
            out.post(report);
        });
        self.task = Some(Task { label, result });
        ctx.request_repaint();
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(result) = self.task.as_ref().and_then(|task| task.result.take()) else {
            return;
        };
        self.task = None;
        match result {
            Ok(Report::Canceled) => {}
            Ok(Report::Loaded(picture)) => {
                self.page = 0;
                self.state = Some(Session::new(ctx, *picture));
            }
            Ok(Report::Confirm(kind, path)) => self.dialog = Some(Dialog::Replace(kind, path)),
            Ok(Report::Saved(kind, path)) => {
                if let Some(state) = &mut self.state
                    && kind == Kind::Project
                {
                    state.room.board.saved();
                    state.name = project::name(&path);
                }
                self.shell.notice(format!("Saved {}", path.display()));
            }
            Err(e) => self.dialog = Some(Dialog::Error(format!("{e:#}"))),
        }
    }

    fn shortcuts(&mut self, ctx: &Context) -> Option<Action> {
        ctx.input(|i| {
            if let Some(path) = i.raw.dropped_files.iter().find_map(|f| f.path.clone()) {
                return Some(Action::File(path));
            }
            if i.key_pressed(Key::F6) || (self.capture.is_some() && i.key_pressed(Key::Escape)) {
                return Some(Action::Toggle);
            }
            if i.modifiers.command {
                if i.key_pressed(Key::O) {
                    return Some(Action::Open);
                }
                if i.key_pressed(Key::N) {
                    return Some(Action::Blank(1600, 900));
                }
                if i.key_pressed(Key::S) {
                    return Some(Action::Save(Kind::Project));
                }
                if i.key_pressed(Key::E) {
                    return Some(Action::Save(Kind::Png));
                }
                if let Some(state) = &mut self.state {
                    let who = usize::from(i.modifiers.shift);
                    if i.key_pressed(Key::Z) {
                        state.room.control(who, Control::Undo);
                    } else if i.key_pressed(Key::Y) {
                        state.room.control(who, Control::Redo);
                    }
                }
            }
            None
        })
    }

    fn guide(&mut self, ui: &mut Ui, t: Palette) -> Option<Action> {
        let mut action = None;
        pulse_ui::header(ui, "Pairing guide", |ui| {
            if pulse_ui::primary(ui, t, "Start pairing   F6").clicked() {
                action = Some(Action::Toggle);
            }
        });
        ScrollArea::vertical().show(ui, |ui| {
            for (title, body) in [
                ("1    Connect two mice", "Use two mice that Windows reports as separate Raw Input devices. Start pairing, then left-click on A’s mouse and next on B’s. The pairing clicks don’t draw."),
                ("2    Share one board", "Each cursor can use its own tool row. Right-click to cycle tools, roll the wheel to change width, or middle-click to undo your own last mark. Click the ink circle to switch shades."),
                ("3    Review without changing pixels", "Select: click ink to identify its author, or drag a region to highlight it. Click empty space to clear. Point: hold left for a spotlight. Cursors, selections and spotlights aren’t exported."),
                ("4    Pause and save", "Esc, F6, Pause or losing focus releases the shared cursor and cancels unfinished strokes. Pair again in the same order. Save a .duo project to keep separate ink; PNG export flattens a copy."),
            ] {
                pulse_ui::panel(ui, t, |ui| {
                    ui.label(pulse_ui::section(title));
                    ui.label(body);
                });
            }
            ui.horizontal(|ui| {
                ui.label("Pointer speed");
                ui.add(Slider::new(&mut self.speed, 0.2..=2.5).suffix("×"));
                if ui.button("Reset").clicked() { self.speed = 1.; }
            });
            ui.label(pulse_ui::small(t, "Duo listens only while paired and focused. No global hooks, network connection or stored device identifiers."));
        });
        action
    }

    fn workspace(&mut self, ui: &mut Ui, t: Palette) -> Option<Action> {
        let live = self.capture.is_some();
        let mut action = None;
        let mut pause = Rect::NOTHING;
        if !live {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding.x = 9.;
                if ui
                    .button("Open…")
                    .on_hover_text("Open an image or .duo project   Ctrl+O")
                    .clicked()
                {
                    action = Some(Action::Open);
                }
                ui.menu_button("New", |ui| {
                    for (w, h) in [(1600, 900), (1920, 1080), (1200, 1200), (1080, 1440)] {
                        if ui.button(format!("Whiteboard   {w} × {h}")).clicked() {
                            action = Some(Action::Blank(w, h));
                            ui.close();
                        }
                    }
                });
                ui.add_enabled_ui(self.state.is_some(), |ui| {
                    if ui
                        .button("Save project")
                        .on_hover_text("Save editable .duo board   Ctrl+S")
                        .clicked()
                    {
                        action = Some(Action::Save(Kind::Project));
                    }
                    if ui
                        .button("Export PNG")
                        .on_hover_text("Flatten ink and picture   Ctrl+E")
                        .clicked()
                    {
                        action = Some(Action::Save(Kind::Png));
                    }
                    if pulse_ui::primary(ui, t, "Start pairing   F6").clicked() {
                        action = Some(Action::Toggle);
                    }
                });
            });
        }
        let Some(state) = &mut self.state else {
            return action;
        };
        let size = vec2(state.base.width() as f32, state.base.height() as f32);
        if live {
            ui.horizontal(|ui| {
                pulse_ui::badge(ui, t, "LIVE");
                let status = match state.room.players.iter().position(|p| p.device.is_none()) {
                    Some(0) => "Left-click mouse A to pair",
                    Some(_) => "Left-click a different mouse to pair B",
                    None => "Two mice connected",
                };
                ui.label(pulse_ui::section(status));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pause = pulse_ui::primary(ui, t, "Pause   Esc").rect;
                    if ui.available_width() > 240. {
                        ui.label(pulse_ui::small(t, "F6 to release the pointer"));
                    }
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [(ui.available_width() - 340.).max(100.), 24.],
                    Label::new(pulse_ui::section(&state.name))
                        .truncate()
                        .halign(Align::Min),
                )
                .on_hover_text(&state.name);
                ui.label(pulse_ui::small(
                    t,
                    format!(
                        "{} × {} px  ·  {} marks",
                        size.x,
                        size.y,
                        state.room.board.layers.len()
                    ),
                ));
                if state.room.board.dirty() {
                    pulse_ui::badge(ui, t, "Unsaved");
                }
            });
        }
        let mut controls = [Vec::new(), Vec::new()];
        for (who, row) in controls.iter_mut().enumerate() {
            if let Some(control) = player_row(ui, t, &state.room, live, who, row) {
                state.room.control(who, control);
            }
        }
        let tip = if live {
            "Right-click: next tool     •     Wheel: ink width     •     Middle-click: undo     •     Click your own row to change tools"
        } else {
            "Start pairing, then left-click each mouse in order. Open a picture, drop a file or use this board."
        };
        ui.add(Label::new(pulse_ui::small(t, tip)).truncate())
            .on_hover_text(tip);
        let (view, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        let scale = ((view.size() - Vec2::splat(24.)) / size)
            .min_elem()
            .max(0.001);
        let layout = room::Layout {
            client: ui.ctx().content_rect().shrink(1.),
            paper: Rect::from_center_size(view.center(), size * scale),
            pixels: size,
            speed: self.speed / ui.ctx().pixels_per_point(),
            controls,
            pause,
        };
        if let Some(capture) = &self.capture {
            let events = capture.drain();
            if !events.is_empty() {
                ui.ctx().request_repaint();
            }
            for event in events {
                match event {
                    raw::Event::Mouse(packet) => match state.room.route(packet, &layout) {
                        Ok(false) => {}
                        Ok(true) => {
                            action = Some(Action::Toggle);
                            break;
                        }
                        Err(e) => self.shell.notice(e.to_string()),
                    },
                    raw::Event::Removed(device) => {
                        if let Some(who) = state.room.remove(device) {
                            self.shell.notice(format!(
                                "Mouse {} disconnected. Left-click a replacement to pair.",
                                NAMES[who]
                            ));
                        }
                    }
                    raw::Event::Paused(message) => {
                        self.shell.notice(message);
                        action = Some(Action::Toggle);
                        break;
                    }
                }
            }
            ui.ctx().set_cursor_icon(CursorIcon::None);
            preview::cursors(ui.ctx(), &state.room.players);
        } else {
            response.context_menu(|ui| {
                for (label, choice) in [
                    ("Start pairing", Action::Toggle),
                    ("Open picture or board…", Action::Open),
                    ("Save project…", Action::Save(Kind::Project)),
                    ("Export PNG…", Action::Save(Kind::Png)),
                ] {
                    if ui.button(label).clicked() {
                        action = Some(choice);
                        ui.close();
                    }
                }
            });
        }
        state.preview.show(ui, view, &layout, &state.room, t);
        action
    }

    fn prompt(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let title = match dialog {
            Dialog::Discard(_) => "Discard unsaved work?",
            Dialog::Replace(..) => "Replace this file?",
            Dialog::Error(_) => "Duo couldn’t complete that",
        };
        let mut confirmed = false;
        let closed = pulse_ui::dialog(ctx, self.shell.t, title, |ui| {
            let label = match &dialog {
                Dialog::Discard(_) => {
                    ui.label("This board has unsaved edits. A PNG is a flattened copy, not an editable project. Cancel to save a .duo file first.");
                    "Discard"
                }
                Dialog::Replace(_, path) => {
                    ui.label(format!(
                        "The existing file will be replaced:\n{}",
                        path.display()
                    ));
                    "Replace"
                }
                Dialog::Error(error) => {
                    ui.label(error);
                    return ui.button("OK").clicked();
                }
            };
            ui.horizontal(|ui| {
                confirmed = ui.button(label).clicked();
                ui.button("Cancel").clicked() || confirmed
            })
            .inner
        });
        if !closed {
            self.dialog = Some(dialog);
        } else if confirmed {
            let action = match dialog {
                Dialog::Discard(action) => action,
                Dialog::Replace(kind, path) => Action::Replace(kind, path),
                Dialog::Error(_) => return,
            };
            self.execute(ctx, frame, action, true);
        }
    }
}

fn player_row(
    ui: &mut Ui,
    t: Palette,
    room: &Room,
    live: bool,
    who: usize,
    hits: &mut Vec<(Rect, Control)>,
) -> Option<Control> {
    let player = &room.players[who];
    let mut clicked = None;
    Frame::NONE
        .fill(t.panel)
        .corner_radius(9)
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size = vec2(29., 29.);
                ui.spacing_mut().button_padding = vec2(7., 4.);
                ui.spacing_mut().item_spacing.x = 5.;
                let (badge, _) = ui.allocate_exact_size(vec2(28., 28.), Sense::hover());
                ui.painter()
                    .circle_filled(badge.center(), 13., cursor_color(who));
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    NAMES[who],
                    pulse_ui::bold(15.),
                    Color32::WHITE,
                );
                let mut bind = |r: Response, control: Control| {
                    if !r.enabled() {
                        return;
                    }
                    hits.push((r.rect, control));
                    if live && player.device.is_some() && r.rect.contains(player.cursor) {
                        r.ctx.layer_painter(r.layer_id).rect_stroke(
                            r.rect,
                            6,
                            Stroke::new(2_f32, cursor_color(who)),
                            StrokeKind::Inside,
                        );
                    } else if !live && r.clicked() {
                        clicked = Some(control);
                    }
                };
                for tool in Tool::ALL {
                    bind(
                        ui.selectable_label(player.tool == tool, tool.label()),
                        Control::Tool(tool),
                    );
                }
                ui.separator();
                let [r, g, b] = player.ink(who);
                let (swatch, response) = ui.allocate_exact_size(vec2(27., 29.), Sense::click());
                ui.painter()
                    .circle_filled(swatch.center(), 10., Color32::from_rgb(r, g, b));
                bind(response.on_hover_text("Next ink shade"), Control::Color);
                bind(
                    ui.button("−").on_hover_text("Thinner ink"),
                    Control::Width(-1.),
                );
                ui.add_sized(
                    [44., 24.],
                    Label::new(pulse_ui::small(t, format!("{:.0} px", player.width))),
                );
                bind(
                    ui.button("+").on_hover_text("Thicker ink"),
                    Control::Width(1.),
                );
                bind(
                    ui.add_enabled(room.board.can_undo(who), Button::new("Undo")),
                    Control::Undo,
                );
                bind(
                    ui.add_enabled(room.board.can_redo(who), Button::new("Redo")),
                    Control::Redo,
                );
                if live && ui.available_width() > 86. {
                    let status = if player.device.is_some() {
                        "Paired"
                    } else {
                        "Click to pair"
                    };
                    ui.label(pulse_ui::small(t, status));
                }
            });
        });
    clicked
}

impl eframe::App for Duo {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.poll(ctx);
        if self.startup {
            self.startup = false;
            self.execute(ctx, frame, Action::Blank(1600, 900), true);
        }
        if self.capture.is_some() && !ctx.input(|i| i.focused) {
            self.pause(ctx);
            self.shell.notice("Pairing paused when Duo lost focus.");
        }
        if !self.exiting && ctx.input(|i| i.viewport().close_requested()) {
            self.pause(ctx);
            if self.task.is_some() || self.state.as_ref().is_some_and(|s| s.room.board.dirty()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if self.task.is_none() {
                    self.dialog = Some(Dialog::Discard(Action::Close));
                } else {
                    self.shell
                        .notice("Wait for the file operation to finish before closing.");
                }
            }
        }
        let enabled = self.task.is_none() && self.dialog.is_none();
        let mut action = if enabled { self.shortcuts(ctx) } else { None };
        if self.capture.is_none() {
            self.shell.nav(
                ctx,
                &mut self.page,
                &[("\u{e8a5}", "Board"), ("\u{e897}", "Pairing guide")],
                "F6    Pair / pause",
            );
        }
        let t = self.shell.t;
        pulse_ui::body(t).show(ctx, |ui| {
            if !enabled {
                ui.disable();
            }
            let selected = if self.page == 0 {
                self.workspace(ui, t)
            } else {
                self.guide(ui, t)
            };
            action = selected.or(action.take());
        });
        if enabled && let Some(action) = action {
            self.execute(ctx, frame, action, false);
        }
        if let Some(task) = &self.task {
            Area::new("progress".into())
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    pulse_ui::card(t).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(task.label);
                        })
                    });
                });
        }
        self.prompt(ctx, frame);
        self.shell.finish(ctx);
    }
}
