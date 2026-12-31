// Keep the board's geometry, per-player history and PNG rasterizer independent
// of the classic UI. Its texture conversion now targets a WinUI WriteableBitmap.
extern crate self as pulse_ui;
pub mod egui {
    pub use ecolor::Color32;
    pub use emath::{Pos2, Rect, Vec2, pos2, vec2};

    pub struct ColorImage(pub Vec<u8>);

    impl ColorImage {
        pub fn from_rgba_unmultiplied(size: [usize; 2], bytes: &[u8]) -> Self {
            let mut data = Vec::with_capacity(size[0] * size[1] * 4);
            for p in bytes.as_chunks::<4>().0 {
                let premultiply = |c: u8| ((u16::from(c) * u16::from(p[3]) + 127) / 255) as u8;
                data.extend([
                    premultiply(p[2]),
                    premultiply(p[1]),
                    premultiply(p[0]),
                    p[3],
                ]);
            }
            Self(data)
        }
    }
}

#[path = r"..\..\..\src\pixels.rs"]
pub mod pixels;
#[path = r"..\..\..\src\room.rs"]
pub mod room;
