use crate::pixels::{Mark, Shape};
use anyhow::{Result, ensure};
use pulse_ui::egui::{Color32, Pos2, Rect, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const NAMES: [&str; 2] = ["A", "B"];
const COLORS: [[[u8; 3]; 3]; 2] = [
    [[24, 108, 234], [0, 159, 148], [117, 67, 221]],
    [[232, 78, 36], [215, 34, 119], [182, 117, 0]],
];
const MAX_MARKS: usize = 4096;
const MAX_POINTS: usize = 300_000;

pub fn cursor_color(who: usize) -> Color32 {
    let [r, g, b] = COLORS[who][0];
    Color32::from_rgb(r, g, b)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Layer {
    #[serde(skip)]
    pub id: u64,
    pub who: usize,
    pub mark: Mark,
}

pub type Layers = Vec<Arc<Layer>>;

#[derive(Default)]
pub struct Board {
    pub layers: Layers,
    redo: [Layers; 2],
    sequence: u64,
    saved: Vec<u64>,
    points: usize,
}

impl Board {
    pub fn from_layers(layers: Vec<Layer>, size: Vec2) -> Result<Self> {
        ensure!(
            layers.len() <= MAX_MARKS,
            "This project contains too many strokes."
        );
        let mut board = Self::default();
        for layer in layers {
            let mark = layer.mark;
            let max_points = if mark.shape == Shape::Pen { 65_536 } else { 2 };
            ensure!(
                layer.who < 2
                    && (1.0..=48.0).contains(&mark.width)
                    && (1..=max_points).contains(&mark.points.len())
                    && mark.points.iter().all(|&[x, y]| {
                        (0.0..=size.x).contains(&x) && (0.0..=size.y).contains(&y)
                    }),
                "This project contains an invalid stroke."
            );
            board.push(layer.who, mark)?;
        }
        board.saved();
        Ok(board)
    }

    pub fn dirty(&self) -> bool {
        !self
            .saved
            .iter()
            .copied()
            .eq(self.layers.iter().map(|l| l.id))
    }

    pub fn saved(&mut self) {
        self.saved = self.layers.iter().map(|l| l.id).collect();
    }

    pub fn can_undo(&self, who: usize) -> bool {
        self.layers.iter().any(|l| l.who == who)
    }

    pub fn can_redo(&self, who: usize) -> bool {
        !self.redo[who].is_empty()
    }

    fn push(&mut self, who: usize, mark: Mark) -> Result<()> {
        // Retain enough capacity to redo the other person's work after an independent edit.
        let other = &self.redo[1 - who];
        let points = self.points + mark.points.len();
        ensure!(
            self.layers.len() + other.len() < MAX_MARKS
                && points + other.iter().map(|l| l.mark.points.len()).sum::<usize>() <= MAX_POINTS,
            "This board is full. Save the project or export a PNG and start a new board."
        );
        self.sequence += 1;
        self.layers.push(Arc::new(Layer {
            id: self.sequence,
            who,
            mark,
        }));
        self.points = points;
        self.redo[who].clear();
        Ok(())
    }

    fn undo(&mut self, who: usize) -> Option<u64> {
        let index = self.layers.iter().rposition(|l| l.who == who)?;
        let layer = self.layers.remove(index);
        let id = layer.id;
        self.points -= layer.mark.points.len();
        self.redo[who].push(layer);
        Some(id)
    }

    fn redo(&mut self, who: usize) {
        if let Some(layer) = self.redo[who].pop() {
            // Reinsert at the original z-order, not above later work from the other mouse.
            let index = self.layers.partition_point(|l| l.id < layer.id);
            self.points += layer.mark.points.len();
            self.layers.insert(index, layer);
        }
    }

    fn hit(&self, point: Pos2, tolerance: f32) -> Option<Selection> {
        self.layers.iter().rev().find_map(|layer| {
            let mark = &layer.mark;
            let mut hit = false;
            mark.segments(|a, b| {
                let d = b - a;
                let t = ((point - a).dot(d) / d.length_sq().max(0.0001)).clamp(0., 1.);
                hit |= point.distance(a + d * t) <= mark.width * 0.5 + tolerance;
            });
            hit.then(|| Selection {
                bounds: mark.bounds(),
                layer: Some((layer.id, layer.who)),
            })
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Arrow,
    Box,
    Select,
    Point,
}

impl Tool {
    pub const ALL: [Self; 5] = [Self::Pen, Self::Arrow, Self::Box, Self::Select, Self::Point];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pen => "Pen",
            Self::Arrow => "Arrow",
            Self::Box => "Box",
            Self::Select => "Select",
            Self::Point => "Point",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Control {
    Tool(Tool),
    Color,
    Width(f32),
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub bounds: Rect,
    pub layer: Option<(u64, usize)>,
}

pub enum Gesture {
    Ink(Mark),
    Select(Pos2),
    Point,
}

pub struct Player {
    pub device: Option<usize>,
    pub cursor: Pos2,
    pub tool: Tool,
    pub width: f32,
    pub selection: Option<Selection>,
    pub gesture: Option<Gesture>,
    shade: usize,
}

impl Player {
    fn new(tool: Tool) -> Self {
        Self {
            device: None,
            cursor: Pos2::ZERO,
            tool,
            width: 6.,
            selection: None,
            gesture: None,
            shade: 0,
        }
    }

    pub fn ink(&self, who: usize) -> [u8; 3] {
        COLORS[who][self.shade]
    }

    fn disconnect(&mut self) {
        self.device = None;
        if matches!(self.gesture.take(), Some(Gesture::Select(_))) {
            self.selection = None;
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Packet {
    pub device: usize,
    pub movement: Vec2,
    pub absolute: bool,
    pub pressed: bool,
    pub released: bool,
    pub cycle: bool,
    pub undo: bool,
    pub wheel: f32,
}

pub struct Layout {
    pub client: Rect,
    pub paper: Rect,
    pub pixels: Vec2,
    pub speed: f32,
    pub controls: [Vec<(Rect, Control)>; 2],
    pub pause: Rect,
}

impl Layout {
    pub fn scale(&self) -> f32 {
        self.paper.width() / self.pixels.x
    }

    pub fn screen(&self, point: Pos2) -> Pos2 {
        self.paper.min + point.to_vec2() * self.scale()
    }

    fn on_paper(&self, pos: Pos2) -> Pos2 {
        ((pos - self.paper.min) / self.scale())
            .clamp(Vec2::ZERO, self.pixels)
            .to_pos2()
    }
}

pub struct Room {
    pub board: Board,
    pub players: [Player; 2],
    active: bool,
}

impl Room {
    pub fn new(board: Board) -> Self {
        Self {
            board,
            players: [Player::new(Tool::Pen), Player::new(Tool::Arrow)],
            active: false,
        }
    }

    pub fn start(&mut self) {
        self.active = true;
    }

    pub fn pause(&mut self) {
        self.active = false;
        for player in &mut self.players {
            player.disconnect();
        }
    }

    pub fn remove(&mut self, device: usize) -> Option<usize> {
        let who = self.players.iter().position(|p| p.device == Some(device))?;
        self.players[who].disconnect();
        Some(who)
    }

    pub fn control(&mut self, who: usize, action: Control) {
        let player = &mut self.players[who];
        match action {
            Control::Undo => {
                if player.gesture.take().is_some() {
                    player.selection = None;
                } else if let Some(id) = self.board.undo(who) {
                    for other in &mut self.players {
                        if other
                            .selection
                            .and_then(|s| s.layer)
                            .is_some_and(|l| l.0 == id)
                        {
                            other.selection = None;
                        }
                    }
                }
            }
            Control::Redo => self.board.redo(who),
            Control::Tool(tool) => {
                player.gesture = None;
                player.selection = None;
                player.tool = tool;
            }
            Control::Color => player.shade = (player.shade + 1) % COLORS[who].len(),
            Control::Width(amount) => player.width = (player.width + amount).clamp(1., 48.),
        }
    }

    /// Returns true when a bound pointer presses the shared Pause button.
    pub fn route(&mut self, packet: Packet, layout: &Layout) -> Result<bool> {
        if !self.active || packet.device == 0 {
            return Ok(false);
        }
        let Some(who) = self
            .players
            .iter()
            .position(|p| p.device == Some(packet.device))
        else {
            // Pair by an explicit click, not incidental trackpad motion. Consume that first click.
            if packet.pressed
                && let Some(who) = self.players.iter().position(|p| p.device.is_none())
            {
                let player = &mut self.players[who];
                player.device = Some(packet.device);
                player.cursor = layout
                    .paper
                    .lerp_inside(vec2(if who == 0 { 0.32 } else { 0.68 }, 0.5));
            }
            return Ok(false);
        };
        let player = &mut self.players[who];
        let cursor = if packet.absolute {
            layout.client.lerp_inside(packet.movement / 65_535.)
        } else {
            player.cursor + packet.movement * layout.speed
        };
        player.cursor = layout.client.clamp(cursor);
        if packet.undo {
            self.control(who, Control::Undo);
            return Ok(false);
        }
        if packet.cycle {
            let next = (player.tool as usize + 1) % Tool::ALL.len();
            self.control(who, Control::Tool(Tool::ALL[next]));
            return Ok(false);
        }
        if packet.wheel != 0. {
            player.width = (player.width + packet.wheel).clamp(1., 48.);
        }
        let point = layout.on_paper(player.cursor);
        if packet.pressed && player.gesture.is_none() {
            if layout.pause.contains(player.cursor) {
                return Ok(true);
            }
            if let Some(&(_, action)) = layout.controls[who]
                .iter()
                .find(|(rect, _)| rect.contains(player.cursor))
            {
                self.control(who, action);
                return Ok(false);
            }
            if !layout.paper.contains(player.cursor) {
                return Ok(false);
            }
            player.gesture = Some(match player.tool {
                Tool::Point => Gesture::Point,
                Tool::Select => Gesture::Select(point),
                tool => {
                    let shape = match tool {
                        Tool::Arrow => Shape::Arrow,
                        Tool::Box => Shape::Box,
                        _ => Shape::Pen,
                    };
                    Gesture::Ink(Mark::new(shape, player.width, player.ink(who), point))
                }
            });
        }
        match &mut player.gesture {
            Some(Gesture::Ink(mark)) => mark.extend(point),
            Some(Gesture::Select(start)) => {
                player.selection = Some(Selection {
                    bounds: Rect::from_two_pos(*start, point),
                    layer: None,
                });
            }
            _ => {}
        }
        if packet.released {
            match player.gesture.take() {
                Some(Gesture::Ink(mark)) => self.board.push(who, mark)?,
                Some(Gesture::Select(start)) if start.distance(point) * layout.scale() < 5. => {
                    player.selection = self.board.hit(point, 5. / layout.scale());
                }
                _ => {}
            }
        }
        Ok(false)
    }
}
