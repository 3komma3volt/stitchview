# StitchView

<img src="assets/appicon.png" width="128" height="128" alt="StitchView application icon">

Small cross-platform desktop prototype for viewing PES, JEF, and VP3 embroidery files. Its completely vibe-coded because a needed a quick and simple viewer for these files.

![StitchView screenshot](assets/screenshot.png)

## Features

- Open PES, JEF, and VP3 files from the native dialog, drag and drop, or **Open with**.
- Load patterns in the background and display stitching in line view or a shaded, rounded thread view.
- Preserve stitch order, jump movements, thread colors, and stitch counts.
- Navigate between supported files in the current folder using bottom buttons or arrow keys.
- Zoom, pan, and fit patterns to the drawing area.
- Toggle used colors, a millimeter grid, dimension rulers, and a dark drawing background.

## Getting Started

Requirements: current stable Rust toolchain (Rust 1.95 or newer).

```text
cargo run
```

On Linux, eframe requires OpenGL/X11 or Wayland support. Depending on the distribution, additional system packages may be required.

## Usage

1. Click **Open embroidery file…** and select a `.pes`, `.jef`, or `.vp3` file.
2. Switch between **Line View** and **Thread View**.
3. Zoom on the drawing area using the mouse wheel.
4. Pan the view by holding the primary or middle mouse button.
5. Click **Fit to Pattern** to restore scaling and centering.
6. Drag and drop a supported file directly onto the view.
7. Open a supported file with the application from the operating system file manager.
8. Use **Previous file**, **Next file**, or the left/right arrow keys to browse other supported files in the same folder.
9. Show or hide used colors, the millimeter grid, and the dark drawing background using the toolbar.

For manual testing, use the included [`assets/heart.pes`](assets/heart.pes) or load another valid PES, JEF, or VP3 file through the dialog, drag-and-drop, or **Open with**.

## Structure

- `src/parser.rs`: replaceable parser interface and `rustitch` adapter
- `src/model.rs`: parser-neutral internal embroidery model
- `src/viewport.rs`: independent pattern-to-screen transformation
- `src/app.rs`: UI, background loading, rulers, grid, and rendering

## Parser Evaluation

The evaluation is based on `rustitch` 0.2.2. PES continues to use StitchView's validated PEC stitch decoder, because the library decoder skips only two bytes of the three-byte `FE B0 <Byte>` color-change sequence. JEF and VP3 use the library's format-specific decoders and the same internal rendering model.

## Known Limitations

- PES is read through the embedded PEC stitch stream. Extended PES vector content, metadata, or data outside the PEC block is not rendered as embroidery movement.
- JEF and VP3 are rendered from their supported stitch streams using the decoder behavior available in `rustitch`.
- PEC colors are converted to RGB using the palette provided by `rustitch`. They may differ from physical thread colors.
- Thread view uses layered shadow, edge shading, and highlights to suggest thread volume; it is not a fabric or material simulation.
- Drawing is synchronous, while file reading and parsing run in the background. Very large files may still produce many lines during rendering.
- Rulers use 10 pattern units per millimeter.
