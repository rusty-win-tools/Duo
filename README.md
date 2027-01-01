<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Duo: Draw and review together using two mice"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Duo</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Duo/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Duo/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Duo/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Duo/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#pair-and-review">Pair and review</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Duo/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Draw on the same Windows whiteboard with two physical mice. Each person has a pointer and tools of their own. Save an editable project or export a single PNG.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Duo/releases/latest/download/Duo-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Duo/releases/latest/download/Duo-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Duo/releases/latest/download/Duo-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Duo/releases/latest/download/Duo-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Duo** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Duo.exe`. Keep `rusty-duo-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Duo.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Duo-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Duo/releases/latest/download/SHA256SUMS.txt) from the same release.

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
- Device controls use no network, telemetry, remote control or persistent device identifiers. The shell keeps appearance preferences and a single-instance lock under `%LOCALAPPDATA%\Rusty\Duo.WinUI`.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Duo.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Duo.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyDuo.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Duo.exe` in the build output. Keep `rusty-duo-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust with the matching Windows MSVC target, Visual C++ build tools and Windows SDK. Run `.\release.ps1` here, or `.\release.ps1 -Architecture arm64` with the ARM64 tools installed. `cargo test --locked` exercises packet routing, independent history, selection and file round trips without driving the system pointer. A live integration check needs two physical mice. Dependencies include the vendored `pulse_ui` (eframe/egui), `windows-sys`, `image`, `serde`, `serde_json`, `rfd` and `tempfile`. The GUI uses the OpenGL renderer.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
