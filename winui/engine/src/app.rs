use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use emath::{Pos2, Rect, Vec2, vec2};
use image::{ImageFormat, Rgba, RgbaImage};
use rusty_duo_engine::{
    pixels::{self, MAX_SIDE},
    room::{Board, Control, Layer, Layout, Packet, Room, Tool},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const HEADER: &[u8] = b"DUOBOARD\x01";
const METADATA: usize = 16 << 20;
const TILE_PIXELS: u32 = 1 << 20;

#[derive(Default)]
pub struct Engine {
    current: Sheet,
    opening: Option<Sheet>,
}

struct Sheet {
    name: String,
    base: RgbaImage,
    room: Room,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    State,
    New {
        width: u32,
        height: u32,
        discard: bool,
    },
    Prepare {
        paths: [PathBuf; 1],
    },
    Picture {
        first: u32,
        rows: u32,
    },
    CancelOpen,
    Open {
        discard: bool,
    },
    Save {
        path: PathBuf,
        project: bool,
        replace: bool,
    },
    Stroke {
        who: usize,
        tool: String,
        width: f32,
        points: Vec<[f32; 2]>,
        scale: Option<f32>,
    },
    Control {
        who: usize,
        action: String,
    },
}

impl Default for Sheet {
    fn default() -> Self {
        Self::blank(1600, 900)
    }
}

fn check_path(path: &Path, extensions: &[&str]) -> Result<()> {
    ensure!(
        crate::store::local(path)
            && !path
                .components()
                .any(|p| p == std::path::Component::ParentDir),
        "Choose a local file on a drive."
    );
    ensure!(
        path.extension()
            .is_some_and(|ext| extensions.iter().any(|s| ext.eq_ignore_ascii_case(s))),
        "Choose a file ending in .{}.",
        extensions.join(", .")
    );
    Ok(())
}

impl Sheet {
    fn blank(w: u32, h: u32) -> Self {
        Self {
            name: "Whiteboard".into(),
            base: RgbaImage::from_pixel(w, h, Rgba([255; 4])),
            room: Room::new(Board::default()),
        }
    }

    fn read(mut input: impl BufRead + Seek, name: String, project: bool) -> Result<Self> {
        let mut layers: Vec<Layer> = vec![];
        if project {
            let mut header = [0; 9];
            input.read_exact(&mut header)?;
            ensure!(header == HEADER, "Unsupported Duo board.");
            let mut size = [0; 4];
            input.read_exact(&mut size)?;
            let size = u32::from_le_bytes(size) as usize;
            ensure!(size <= METADATA, "Invalid project metadata size.");
            let mut data = vec![0; size];
            input.read_exact(&mut data)?;
            layers = serde_json::from_slice(&data).context("Invalid Duo strokes")?;
        }
        let expected = if project {
            ImageFormat::Png
        } else {
            ImageFormat::from_path(&name)?
        };
        let mut prefix = [0; 16];
        input.read_exact(&mut prefix)?;
        ensure!(
            image::guess_format(&prefix)? == expected,
            "The image type does not match the filename."
        );
        input.seek(SeekFrom::Current(-16))?;
        let base = pixels::decode(input, MAX_SIDE)?;
        let board = Board::from_layers(layers, vec2(base.width() as f32, base.height() as f32))?;
        Ok(Self {
            name,
            base,
            room: Room::new(board),
        })
    }

    fn write(&self, out: &mut dyn Write, project: bool) -> Result<()> {
        if project {
            let data = serde_json::to_vec(&self.room.board.layers)?;
            ensure!(data.len() <= METADATA, "Project metadata exceeds 16 MiB.");
            out.write_all(HEADER)?;
            out.write_all(&(data.len() as u32).to_le_bytes())?;
            out.write_all(&data)?;
            pixels::png(out, &self.base)
        } else {
            let mut flat = self.base.clone();
            for layer in &self.room.board.layers {
                layer.mark.render(&mut flat, Pos2::ZERO);
            }
            pixels::png(out, &flat)
        }
    }

    fn stroke(
        &mut self,
        who: usize,
        tool: &str,
        width: f32,
        points: Vec<[f32; 2]>,
        scale: f32,
    ) -> Result<()> {
        ensure!(
            who < 2 && (1.0..=48.).contains(&width),
            "Choose a player and a width from 1 to 48."
        );
        let tool = Tool::ALL
            .into_iter()
            .find(|t| t.label() == tool)
            .context("Select a drawing tool.")?;
        let size = vec2(self.base.width() as f32, self.base.height() as f32);
        let paper = Rect::from_min_size(Pos2::ZERO, size);
        ensure!(
            scale.is_finite() && scale > 0. && scale <= 65536.,
            "Invalid board scale."
        );
        ensure!(
            (1..=65536).contains(&points.len())
                && points.iter().all(|p| paper.contains(Pos2::from(*p))),
            "Keep the stroke inside the board (up to 65,536 points)."
        );
        self.room.control(who, Control::Tool(tool));
        self.room.players[who].width = width;
        let scale = if tool == Tool::Select { scale } else { 1. };
        let paper = Rect::from_min_size(Pos2::ZERO, size * scale);
        let layout = Layout {
            client: paper,
            paper,
            pixels: size,
            speed: 1.,
            controls: [vec![], vec![]],
            pause: Rect::NOTHING,
        };
        // WinUI owns pointer capture. Route only completed board-local gestures,
        // with session player numbers, never device handles or desktop coordinates.
        self.room.start();
        let device = who + 1;
        self.room.players[who].device = Some(device);
        let last = points.len() - 1;
        let result = points.into_iter().enumerate().try_for_each(|(i, p)| {
            self.room.players[who].cursor = Pos2::from(p) * scale;
            self.room
                .route(
                    Packet {
                        device,
                        pressed: i == 0,
                        released: i == last,
                        movement: Vec2::ZERO,
                        ..Default::default()
                    },
                    &layout,
                )
                .map(|_| ())
        });
        self.room.pause();
        result
    }

    fn descriptor(&self) -> Value {
        let (w, h) = self.base.dimensions();
        json!({
            "width":w, "height":h, "rows":TILE_PIXELS/w,
            "transparent":self.base.pixels().any(|px|px[3]!=255)
        })
    }

    fn pixels(&self, first: u32, rows: u32) -> Result<Value> {
        let (width, height) = self.base.dimensions();
        ensure!(
            first < height && rows > 0 && rows <= height - first && rows <= TILE_PIXELS / width,
            "Choose a row range inside the picture."
        );
        let strip = image::imageops::crop_imm(&self.base, 0, first, width, rows).to_image();
        Ok(json!(STANDARD.encode(pixels::texture(&strip).0)))
    }
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let command = serde_json::from_value(request.clone())?;
        if !matches!(command, Request::Picture { .. } | Request::Open { .. }) {
            self.opening = None;
        }
        let current = &mut self.current;
        match command {
            Request::State => {}
            Request::CancelOpen => return Ok(Value::Null),
            Request::New {
                width,
                height,
                discard,
            } => {
                ensure!(
                    discard || !current.room.board.dirty(),
                    "Confirm discarding unsaved marks."
                );
                pixels::check_size((width, height), MAX_SIDE)?;
                *current = Sheet::blank(width, height);
            }
            Request::Prepare { paths: [path] } => {
                check_path(&path, &["duo", "png", "jpg", "jpeg", "bmp", "webp"])?;
                ensure!(
                    path.symlink_metadata()?.is_file(),
                    "Choose a regular file, not a link or folder."
                );
                let file = File::open(&path)?;
                let metadata = file.metadata()?;
                ensure!(metadata.is_file(), "Choose a picture or project.");
                ensure!(metadata.len() <= 256 << 20, "Choose a file up to 256 MiB.");
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let project = path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("duo"));
                let next = Sheet::read(BufReader::new(file), name, project)?;
                return Ok(self.opening.insert(next).descriptor());
            }
            Request::Picture { first, rows } => {
                return self
                    .opening
                    .as_ref()
                    .context("Choose a picture first.")?
                    .pixels(first, rows);
            }
            Request::Open { discard } => {
                ensure!(
                    discard || !current.room.board.dirty(),
                    "Confirm discarding unsaved marks."
                );
                *current = self.opening.take().context("Choose a picture first.")?;
            }
            Request::Save {
                path,
                project,
                replace,
            } => {
                check_path(&path, if project { &["duo"] } else { &["png"] })?;
                pixels::save(&path, replace, |out| current.write(out, project))?;
                if project {
                    current.room.board.saved();
                    current.name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                }
            }
            Request::Stroke {
                who,
                tool,
                width,
                points,
                scale,
            } => current.stroke(who, &tool, width, points, scale.unwrap_or(1.))?,
            Request::Control { who, action } => {
                ensure!(who < 2, "Choose player A or B.");
                current.room.control(
                    who,
                    match action.as_str() {
                        "undo" => Control::Undo,
                        "redo" => Control::Redo,
                        "color" => Control::Color,
                        "clear" => Control::Tool(current.room.players[who].tool),
                        _ => anyhow::bail!("Unknown tool action."),
                    },
                );
            }
        }
        let board = &current.room.board;
        let players=[0,1].map(|who|{
            let player=&current.room.players[who];
            let selection=player.selection.map(|s|{
                let r=s.bounds;
                json!({"rect":[r.left(),r.top(),r.width(),r.height()],"owner":s.layer.map(|(_,who)|who)})
            });
            json!({"ink":player.ink(who),"undo":board.can_undo(who),"redo":board.can_redo(who),"selection":selection})
        });
        Ok(
            json!({"name":current.name,"width":current.base.width(),"height":current.base.height(),
            "dirty":board.dirty(),"players":players,"layers":board.layers}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn independent_undo_restores_order_and_author_after_reopen() -> Result<()> {
        let mut e = Sheet::blank(100, 100);
        e.stroke(0, "Pen", 6., vec![[10., 10.], [90., 90.]], 1.)?;
        e.stroke(1, "Pen", 6., vec![[10., 90.], [90., 10.]], 1.)?;
        let mut bytes = vec![];
        e.write(&mut bytes, true)?;
        let mut reopened = Engine {
            current: Sheet::read(Cursor::new(bytes), "review.duo".into(), true)?,
            opening: None,
        };
        assert!(!reopened.current.room.board.dirty());
        reopened.handle(&json!({"op":"control","action":"undo","who":0}))?;
        assert_eq!(reopened.current.room.board.layers[0].who, 1);
        reopened.handle(&json!({"op":"control","action":"redo","who":0}))?;
        let reopened = &mut reopened.current;
        assert!(!reopened.room.board.dirty());
        reopened.stroke(0, "Select", 4., vec![[50., 50.]], 1.)?;
        assert_eq!(
            reopened.room.players[0].selection.unwrap().layer.unwrap().1,
            1
        );
        let mut png = vec![];
        reopened.write(&mut png, false)?;
        let image = pixels::decode(Cursor::new(png), MAX_SIDE)?;
        assert_eq!(&image[(50, 50)].0[..3], &reopened.room.players[1].ink(1));
        Ok(())
    }

    #[test]
    fn selection_uses_display_distance_and_rejects_mismatched_image_formats() -> Result<()> {
        let mut e = Sheet::blank(100, 100);
        e.stroke(1, "Pen", 2., vec![[40., 40.], [80., 40.]], 1.)?;
        e.stroke(0, "Select", 6., vec![[50., 48.]], 1.)?;
        assert!(e.room.players[0].selection.is_none());
        e.stroke(0, "Select", 6., vec![[50., 48.]], 0.5)?;
        assert_eq!(e.room.players[0].selection.unwrap().layer.unwrap().1, 1);
        let mut png = vec![];
        e.write(&mut png, false)?;
        assert!(Sheet::read(Cursor::new(&png), "board.jpg".into(), false).is_err());
        assert!(Sheet::read(Cursor::new(&png), "board.png".into(), false).is_ok());
        Ok(())
    }

    #[test]
    fn invalid_gestures_and_discard_do_not_lose_marks() -> Result<()> {
        let mut e = Engine {
            current: Sheet::blank(100, 100),
            opening: None,
        };
        e.current
            .stroke(0, "Box", 4., vec![[10., 10.], [30., 30.]], 1.)?;
        assert!(
            e.current
                .stroke(1, "Arrow", 4., vec![[10., 10.], [101., 50.]], 1.)
                .is_err()
        );
        assert!(
            e.current
                .stroke(2, "Pen", 4., vec![[30., 40.]], 1.)
                .is_err()
        );
        assert!(
            e.handle(&json!({"op":"new","width":200,"height":120,"discard":false}))
                .is_err()
        );
        for paths in [
            json!([]),
            json!(["C:\\first.duo", "C:\\second.duo"]),
            json!(["C:\\folder\\..\\a.png"]),
            json!(["relative.png"]),
            json!(["\\\\server\\board.duo"]),
            json!(["C:\\notes.txt"]),
        ] {
            assert!(e.handle(&json!({"op":"prepare","paths":paths})).is_err());
        }
        assert_eq!(e.current.room.board.layers.len(), 1);
        Ok(())
    }

    #[test]
    fn source_strips_keep_native_resolution_and_premultiplied_alpha() -> Result<()> {
        let mut next = Sheet::blank(4096, 300);
        next.base[(4095, 299)] = Rgba([200, 50, 100, 128]);
        let meta = next.descriptor();
        assert_eq!(meta["width"], 4096);
        assert_eq!(meta["transparent"], true);
        let rows = meta["rows"].as_u64().unwrap() as u32;
        assert!(next.pixels(0, rows + 1).is_err());
        assert!(next.pixels(299, 2).is_err());
        let strip = next.pixels(rows, 300 - rows)?;
        let bytes = STANDARD.decode(strip.as_str().unwrap())?;
        assert_eq!(bytes.len(), 4096 * 4 * (300 - rows) as usize);
        assert_eq!(bytes[bytes.len() - 4..], [50, 25, 100, 128]);
        Ok(())
    }

    #[test]
    fn failed_or_cancelled_picture_transfer_keeps_the_dirty_board() -> Result<()> {
        let mut e = Engine {
            current: Sheet::blank(100, 100),
            opening: Some(Sheet::blank(30, 20)),
        };
        e.current.stroke(0, "Pen", 6., vec![[4., 10.]], 1.)?;
        assert!(
            e.handle(&json!({"op":"picture","first":21,"rows":1}))
                .is_err()
        );
        assert!(e.handle(&json!({"op":"open","discard":false})).is_err());
        e.handle(&json!({"op":"cancel_open"}))?;
        assert!(e.handle(&json!({"op":"open","discard":true})).is_err());
        assert!(e.current.room.board.dirty());
        e.opening = Some(Sheet::blank(30, 20));
        let data = e.handle(&json!({"op":"open","discard":true}))?;
        assert_eq!(data["width"], 30);
        assert_eq!(data["dirty"], false);
        Ok(())
    }
}
