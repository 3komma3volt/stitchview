# StitchView

<img src="assets/appicon.png" width="128" height="128" alt="StitchView application icon">

Small cross-platform desktop prototype for viewing PES embroidery files.

![StitchView screenshot](assets/screenshot.png)

## Features

- Open PES embroidery files through a native file dialog.
- Open PES files directly with the application through **Open with**.
- Drag and drop PES files onto the application window.
- Load and parse files asynchronously in a background worker.
- Switch between thin line view and a stronger simulated thread view.
- Preserve stitch order and distinguish normal stitches from jump movements.
- Display thread colors and used stitch counts.
- Zoom with the mouse wheel and pan with the primary or middle mouse button.
- Fit the pattern automatically to the available drawing area.
- Show or hide an optional used-colors panel.
- Show or hide an optional millimeter grid.
- Display horizontal and vertical millimeter rulers with exact pattern end dimensions.
- Show an English loading and error interface.
- Remember whether the colors panel and grid are visible.

## Getting Started

Requirements: current stable Rust toolchain (Rust 1.95 or newer).

```text
cargo run
```

On Linux, eframe requires OpenGL/X11 or Wayland support. Depending on the distribution, additional system packages may be required.

## Usage

1. Click **Open PES file…** and select a `.pes` file.
2. Switch between **Line View** and **Thread View**.
3. Zoom on the drawing area using the mouse wheel.
4. Pan the view by holding the primary or middle mouse button.
5. Click **Fit to Pattern** to restore scaling and centering.
6. Drag and drop a `.pes` file directly onto the view.
7. Open a `.pes` file with the application from the operating system file manager.
8. Show or hide used colors, the millimeter grid, and the ruler markings using the toolbar.

For manual testing, use the included [`assets/heart.pes`](assets/heart.pes) or load any other valid PES file through the dialog, drag-and-drop, or **Open with**.

## Structure

- `src/parser.rs`: replaceable parser interface and `rustitch` adapter
- `src/model.rs`: parser-neutral internal embroidery model
- `src/viewport.rs`: independent pattern-to-screen transformation
- `src/app.rs`: UI, background loading, rulers, grid, and rendering

## Parser Evaluation

The evaluation is based on `rustitch` 0.2.2 from crates.io and its documentation and source code. `rustitch` reads PES/PEC headers and thread colors reliably. However, its PEC stitch decoder skips only two bytes for the three-byte `FE B0 <Byte>` color-change sequence, which can shift or rotate all following color sections. StitchView therefore uses a small validated PEC stitch decoder behind its own parser interface, while headers and palettes continue to come from `rustitch`.

## Known Limitations

- PES is read through the embedded PEC stitch stream. Extended PES vector content, metadata, or data outside the PEC block is not rendered as embroidery movement.
- PEC colors are converted to RGB using the palette provided by `rustitch`. They may differ from physical thread colors.
- Thread view is a simple graphic simulation with wider lines and rounded ends; it is not a fabric or material simulation.
- Drawing is synchronous, while file reading and parsing run in the background. Very large files may still produce many lines during rendering.
- Rulers use 10 pattern units per millimeter.
