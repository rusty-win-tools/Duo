use crate::{
    pixels::{self, Mark, Shape},
    project::{Kind, Picture, Snapshot},
    room::{Board, Control, Layer, Layout, Packet, Room, Tool},
};
use image::{Rgba, RgbaImage};
use pulse_ui::egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::{io::Cursor, sync::Arc};

fn layout() -> Layout {
    let client = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.));
    Layout {
        client,
        paper: client,
        pixels: client.size(),
        speed: 1.,
        controls: [vec![], vec![]],
        pause: Rect::NOTHING,
    }
}

fn click(device: usize) -> Packet {
    Packet {
        device,
        pressed: true,
        released: true,
        ..Packet::default()
    }
}

fn paired() -> Room {
    let mut room = Room::new(Board::default());
    room.start();
    for device in [11, 22] {
        room.route(click(device), &layout()).unwrap();
    }
    room
}

fn crossed() -> Room {
    let mut room = paired();
    room.control(1, Control::Tool(Tool::Pen));
    for device in [11, 22] {
        room.route(
            Packet {
                device,
                pressed: true,
                ..Packet::default()
            },
            &layout(),
        )
        .unwrap();
    }
    for (device, x) in [(11, 54.), (22, -54.)] {
        room.route(
            Packet {
                device,
                movement: vec2(x, 0.),
                ..Packet::default()
            },
            &layout(),
        )
        .unwrap();
    }
    for device in [11, 22] {
        room.route(
            Packet {
                device,
                released: true,
                ..Packet::default()
            },
            &layout(),
        )
        .unwrap();
    }
    room
}

fn scene(room: &Room) -> Snapshot {
    Snapshot {
        base: Arc::new(RgbaImage::from_pixel(100, 100, Rgba([255; 4]))),
        layers: room.board.layers.clone(),
    }
}

#[test]
fn binding_consumes_the_first_click_and_ignores_inactive_or_unidentified_packets() {
    let mut room = Room::new(Board::default());
    room.route(click(11), &layout()).unwrap();
    room.start();
    room.route(click(0), &layout()).unwrap();
    room.route(
        Packet {
            device: 33,
            movement: Vec2::splat(2.),
            ..Packet::default()
        },
        &layout(),
    )
    .unwrap();
    assert!(room.players.iter().all(|p| p.device.is_none()));
    room.route(click(11), &layout()).unwrap();
    assert!(room.board.layers.is_empty());
    room.route(click(11), &layout()).unwrap();
    assert!(room.players[1].device.is_none());
    room.route(click(22), &layout()).unwrap();
    room.route(click(33), &layout()).unwrap();
    assert_eq!(room.board.layers.len(), 1);
    room.pause();
    room.route(click(11), &layout()).unwrap();
    assert!(room.players.iter().all(|p| p.device.is_none()));
    assert_eq!(room.board.layers.len(), 1);
}

#[test]
fn disconnect_cancels_only_that_device_and_never_cross_routes_tools() {
    let mut room = paired();
    let mut view = layout();
    view.controls[1].push((view.client, Control::Tool(Tool::Point)));
    room.route(
        Packet {
            device: 11,
            pressed: true,
            ..Packet::default()
        },
        &view,
    )
    .unwrap();
    assert_eq!(room.players[1].tool, Tool::Arrow);
    room.route(click(22), &view).unwrap();
    assert_eq!(room.players[1].tool, Tool::Point);
    assert!(room.players[0].gesture.is_some());
    room.remove(22);
    room.route(click(33), &view).unwrap();
    assert_eq!(room.players[1].device, Some(33));
    room.route(
        Packet {
            device: 11,
            released: true,
            movement: vec2(40., 5.),
            ..Packet::default()
        },
        &view,
    )
    .unwrap();
    assert_eq!(room.board.layers[0].who, 0);
    assert_eq!(room.board.layers[0].mark.points.last(), Some(&[72., 55.]));
}

#[test]
fn overlapping_interleaved_strokes_keep_the_other_ink_and_restore_original_order() {
    let mut room = crossed();
    let before = scene(&room).flatten();
    assert_eq!(&before[(50, 50)].0[..3], &room.players[1].ink(1));
    room.route(
        Packet {
            device: 11,
            undo: true,
            ..Packet::default()
        },
        &layout(),
    )
    .unwrap();
    assert_eq!(room.board.layers.len(), 1);
    assert_eq!(room.board.layers[0].who, 1);
    assert_eq!(scene(&room).flatten()[(50, 50)], before[(50, 50)]);
    room.route(click(22), &layout()).unwrap();
    room.control(0, Control::Redo);
    assert_eq!(
        room.board.layers.iter().map(|l| l.who).collect::<Vec<_>>(),
        [0, 1, 1]
    );
    room.control(1, Control::Undo);
    assert_eq!(scene(&room).flatten(), before);
    room.control(1, Control::Undo);
    assert_eq!(
        &scene(&room).flatten()[(50, 50)].0[..3],
        &room.players[0].ink(0)
    );
    room.route(click(22), &layout()).unwrap();
    assert!(!room.board.can_redo(1));
}

#[test]
fn selection_identifies_topmost_owner_and_never_deletes_their_work() {
    let mut room = crossed();
    room.control(0, Control::Tool(Tool::Select));
    room.route(
        Packet {
            movement: vec2(-36., 0.),
            ..click(11)
        },
        &layout(),
    )
    .unwrap();
    let picked = room.players[0].selection.unwrap().layer.unwrap();
    assert_eq!(picked.1, 1);
    room.control(0, Control::Undo);
    assert_eq!(room.board.layers[0].id, picked.0);
    room.control(1, Control::Undo);
    assert!(room.players[0].selection.is_none());
    room.route(
        Packet {
            device: 11,
            pressed: true,
            ..Packet::default()
        },
        &layout(),
    )
    .unwrap();
    room.route(
        Packet {
            device: 11,
            released: true,
            movement: vec2(20., 10.),
            ..Packet::default()
        },
        &layout(),
    )
    .unwrap();
    assert_eq!(
        room.players[0].selection.unwrap().bounds.size(),
        vec2(20., 10.)
    );
    assert!(room.board.layers.is_empty());
}

#[test]
fn editable_round_trip_preserves_author_undo_while_export_flattens_only_ink() {
    let room = crossed();
    let snapshot = scene(&room);
    let mut bytes = Vec::new();
    snapshot.write(&mut bytes, Kind::Project).unwrap();
    let project = Picture::read(Cursor::new(bytes), "review.duo".into(), 8192).unwrap();
    assert_eq!(project.base, snapshot.base);
    let mut reopened = Room::new(project.board);
    assert!(!reopened.board.dirty());
    reopened.control(0, Control::Undo);
    assert!(reopened.board.dirty());
    assert_eq!(reopened.board.layers[0].who, 1);
    reopened.control(0, Control::Redo);
    assert!(!reopened.board.dirty());
    let mut png = Vec::new();
    scene(&reopened).write(&mut png, Kind::Png).unwrap();
    assert_eq!(
        pixels::decode(Cursor::new(png), 8192).unwrap(),
        snapshot.flatten()
    );
}

#[test]
fn rejects_invalid_owners_and_coordinates_before_drawing() {
    for (who, p) in [
        (2, Pos2::ZERO),
        (0, pos2(-5., 50.)),
        (1, pos2(f32::NAN, 0.)),
    ] {
        let mark = Mark::new(Shape::Pen, 5., [0; 3], p);
        assert!(Board::from_layers(vec![Layer { who, mark, id: 0 }], Vec2::splat(100.)).is_err());
    }
}
