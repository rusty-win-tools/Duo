# Rusty Duo

![Rusty Duo](docs/images/banner.svg)

Two people, two physical mice, one Windows review board. [Download the latest release](https://github.com/rusty-win-tools/Duo/releases/latest), extract the ZIP for x64 or ARM64 and run `Duo.exe`.

## Pair and review

1. Start on the whiteboard, choose a different size under **New**, or open/drop a PNG, JPEG, BMP, WebP or `.duo` project.
2. Connect two mice and press **F6** or **Start pairing**. Left-click the first mouse for blue **A**, then a different mouse for orange **B**. Pairing clicks do not draw. Both people can now move, press and drag independently, including at the same time.
3. Each cursor can click its own tool row. Choose **Pen**, **Arrow** or **Box** to draw. Click the ink circle for another shade. Right-click cycles tools, the wheel changes width and middle-click undoes that mouse's last mark.
4. In **Select**, click ink to identify its author, drag to highlight a region, or click empty space to clear. **Point** shows a temporary spotlight while held. Selections, spotlights and cursors are for discussion only.
5. Press **Esc** or **F6**, or click **Pause** with either cursor, to release the Windows pointer. Save an editable `.duo` project or export a flattened PNG. Right-click the paused board for quick actions.

| Shortcut | Action |
| --- | --- |
| F6 / Esc | Pair or pause / pause |
| Ctrl+N / Ctrl+O | New 1600 × 900 board / open picture or project |
| Ctrl+Z / Ctrl+Y | A: undo / redo |
| Ctrl+Shift+Z / Ctrl+Shift+Y | B: undo / redo |
| Ctrl+S / Ctrl+E | Save editable project / export full-size PNG |
| Ctrl+B | Toggle the sidebar while paused |

The **Pairing guide** also adjusts motion sensitivity. File actions leave live mode. Finish both gestures first.

## Input and safeguards

- Duo uses foreground Windows Raw Input mouse handles, not a global hook or a simulated second cursor. Live mode temporarily confines and hides the merged system pointer in the focused window. Pausing or losing focus releases it, cancels unfinished gestures and clears device bindings. Re-pair in the same order to resume the same A/B histories.
- Windows must expose separate mouse handles. Some shared receivers, remote desktops, touchpads and virtual environments present only one mouse or no usable device ID. A third mouse cannot take an occupied slot. If a paired mouse disconnects, click a replacement to fill its slot.
- Undo removes only the chosen person's most recent stroke; redo restores its original stacking order. Saving `.duo` embeds the original decoded picture and current marks with their A/B ownership. Reopening preserves independent undo of those marks, not removed marks, device bindings or temporary highlights. PNG export is a flattened copy, not a project save.
- Replacement and discarding unsaved project edits require confirmation. Files are staged in the destination folder before publication. No autosave or crash recovery. Maximum 4096 marks, 300,000 points, 24 megapixels and 8192 pixels per side, subject to GPU texture limits. Pictures become static 8-bit RGBA; source metadata is not preserved.
- No network, telemetry, remote control or persistent device identifiers. The shell keeps appearance preferences and a single-instance lock under `%LOCALAPPDATA%\Duo`.

## Build

Use stable Rust with the matching Windows MSVC target, Visual C++ build tools and Windows SDK. Run `.\release.ps1` here, or `.\release.ps1 -Architecture arm64` with the ARM64 tools installed. `cargo test --locked` exercises packet routing, independent history, selection and file round trips without driving the system pointer. A live integration check needs two physical mice. Dependencies include the vendored `pulse_ui` (eframe/egui), `windows-sys`, `image`, `serde`, `serde_json`, `rfd` and `tempfile`. The GUI uses the OpenGL renderer.
