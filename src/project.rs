use crate::{
    pixels,
    room::{Board, Layer, Layers},
};
use anyhow::{Context, Result, ensure};
use image::{Rgba, RgbaImage};
use pulse_ui::egui::{ColorImage, Pos2, vec2};
use rfd::FileDialog;
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const HEADER: &[u8] = b"DUOBOARD\x01";
const MAX_METADATA: usize = 16 << 20;

pub struct Snapshot {
    pub base: Arc<RgbaImage>,
    pub layers: Layers,
}

impl Snapshot {
    pub fn flatten(&self) -> RgbaImage {
        let mut image = (*self.base).clone();
        for layer in &self.layers {
            layer.mark.render(&mut image, Pos2::ZERO);
        }
        image
    }

    pub fn write(&self, out: &mut dyn Write, kind: Kind) -> Result<()> {
        match kind {
            Kind::Project => {
                let strokes = serde_json::to_vec(&self.layers)?;
                ensure!(
                    strokes.len() <= MAX_METADATA,
                    "Too many marks. Export a PNG instead."
                );
                out.write_all(HEADER)?;
                out.write_all(&(strokes.len() as u32).to_le_bytes())?;
                out.write_all(&strokes)?;
                pixels::png(out, &self.base)
            }
            Kind::Png => pixels::png(out, &self.flatten()),
        }
    }
}

pub struct Picture {
    pub base: Arc<RgbaImage>,
    pub board: Board,
    pub name: String,
    pub preview: ColorImage,
}

impl Picture {
    fn new(base: RgbaImage, layers: Vec<Layer>, name: String) -> Result<Self> {
        let size = vec2(base.width() as f32, base.height() as f32);
        let board = Board::from_layers(layers, size)?;
        let base = Arc::new(base);
        let preview = if board.layers.is_empty() {
            pixels::texture(&base)
        } else {
            let scene = Snapshot {
                base: base.clone(),
                layers: board.layers.clone(),
            };
            pixels::texture(&scene.flatten())
        };
        Ok(Self {
            base,
            board,
            name,
            preview,
        })
    }

    pub fn read(mut reader: impl BufRead + Seek, name: String, limit: u32) -> Result<Self> {
        let mut layers = Vec::new();
        if reader.fill_buf()?.starts_with(HEADER) {
            reader.consume(HEADER.len());
            let mut bytes = [0; 4];
            reader.read_exact(&mut bytes)?;
            let n = u32::from_le_bytes(bytes) as usize;
            ensure!(n <= MAX_METADATA, "Invalid project metadata size.");
            let mut metadata = vec![0; n];
            reader.read_exact(&mut metadata)?;
            layers = serde_json::from_slice(&metadata).context("Cannot read project strokes")?;
        }
        let base = pixels::decode(reader, limit)?;
        Self::new(base, layers, name)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Project,
    Png,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Project => "duo",
            Self::Png => "png",
        }
    }
}

pub enum Job {
    Blank(u32, u32),
    Open(FileDialog),
    File(PathBuf),
    Save(Kind, Snapshot, FileDialog),
    Replace(Kind, Snapshot, PathBuf),
}

pub enum Report {
    Loaded(Box<Picture>),
    Confirm(Kind, PathBuf),
    Saved(Kind, PathBuf),
    Canceled,
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Job {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Open(_) | Self::File(_) => "Opening board…",
            Self::Blank(..) => "Preparing board…",
            Self::Save(Kind::Png, ..) | Self::Replace(Kind::Png, ..) => "Exporting PNG…",
            _ => "Saving project…",
        }
    }

    pub fn run(self, limit: u32) -> Result<Report> {
        let path = match self {
            Self::Blank(w, h) => {
                pixels::check_size((w, h), limit)?;
                let base = RgbaImage::from_pixel(w, h, Rgba([255; 4]));
                return Ok(Report::Loaded(Box::new(Picture::new(
                    base,
                    Vec::new(),
                    "Whiteboard".into(),
                )?)));
            }
            Self::Open(dialog) => {
                let Some(path) = dialog.pick_file() else {
                    return Ok(Report::Canceled);
                };
                path
            }
            Self::File(path) => path,
            Self::Save(kind, snapshot, dialog) => {
                let Some(path) = dialog.save_file() else {
                    return Ok(Report::Canceled);
                };
                let ext = kind.extension();
                ensure!(
                    path.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case(ext)),
                    "Choose a file name that ends in .{ext}."
                );
                if path.try_exists()? {
                    return Ok(Report::Confirm(kind, path));
                }
                pixels::save(&path, false, |out| snapshot.write(out, kind))?;
                return Ok(Report::Saved(kind, path));
            }
            Self::Replace(kind, snapshot, path) => {
                pixels::save(&path, true, |out| snapshot.write(out, kind))?;
                return Ok(Report::Saved(kind, path));
            }
        };
        let file = File::open(&path).with_context(|| format!("Cannot open {}", path.display()))?;
        let picture = Picture::read(BufReader::new(file), name(&path), limit)?;
        Ok(Report::Loaded(Box::new(picture)))
    }
}
