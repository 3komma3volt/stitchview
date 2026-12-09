use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::model::{EmbroideryPattern, MovementKind};
use crate::parser::{PesParser, RustitchPesParser};
use crate::viewport::Viewport;

const PATTERN_UNITS_PER_MM: f32 = 10.0;
const RULER_WIDTH: f32 = 46.0;
const RULER_HEIGHT: f32 = 26.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ViewMode {
    #[default]
    Lines,
    Thread,
}

struct LoadedPattern {
    path: PathBuf,
    pattern: EmbroideryPattern,
}

type LoadResult = Result<LoadedPattern, (PathBuf, String)>;
const SHOW_COLORS_STORAGE_KEY: &str = "stitchview.show_colors";
const SHOW_GRID_STORAGE_KEY: &str = "stitchview.show_grid";

#[derive(Default)]
pub struct StitchViewApp {
    pattern: Option<LoadedPattern>,
    error: Option<String>,
    receiver: Option<Receiver<LoadResult>>,
    viewport: Viewport,
    mode: ViewMode,
    fit_pending: bool,
    show_colors: bool,
    show_grid: bool,
}

impl StitchViewApp {
    pub fn with_initial_file(path: Option<PathBuf>, storage: Option<&dyn eframe::Storage>) -> Self {
        let mut app = Self {
            show_colors: storage
                .and_then(|storage| storage.get_string(SHOW_COLORS_STORAGE_KEY))
                .is_some_and(|value| value == "true"),
            show_grid: storage
                .and_then(|storage| storage.get_string(SHOW_GRID_STORAGE_KEY))
                .is_some_and(|value| value == "true"),
            ..Self::default()
        };
        if let Some(path) = path {
            app.load_path(path);
        }
        app
    }

    fn open_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PES-Stickdatei", &["pes"])
            .pick_file()
        else {
            return;
        };

        self.load_path(path);
    }

    fn load_path(&mut self, path: PathBuf) {
        if !is_pes_file(&path) {
            self.error = Some(format!("{} is not a PES file.", path.display()));
            return;
        }

        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        self.error = None;

        thread::spawn(move || {
            let result = std::fs::read(&path)
                .map_err(|error| (path.clone(), format!("The file could not be read: {error}")))
                .and_then(|data| {
                    RustitchPesParser
                        .parse(&data)
                        .map(|pattern| LoadedPattern {
                            path: path.clone(),
                            pattern,
                        })
                        .map_err(|error| {
                            (
                                path.clone(),
                                format!("The PES file could not be processed: {error}"),
                            )
                        })
                });
            let _ = sender.send(result);
        });
    }

    fn handle_dropped_files(&mut self, ui: &Ui) {
        let paths = ui.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>()
        });

        if let Some(path) = paths.into_iter().find(|path| is_pes_file(path)) {
            self.load_path(path);
        } else if let Some(path) = ui.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        }) {
            self.error = Some(format!(
                "{} is not a PES file. Please drop a file with the .pes extension.",
                path.display()
            ));
        }
    }

    fn poll_load(&mut self) {
        let Some(receiver) = &self.receiver else {
            return;
        };

        match receiver.try_recv() {
            Ok(Ok(loaded)) => {
                self.pattern = Some(loaded);
                self.receiver = None;
                self.fit_pending = true;
            }
            Ok(Err((path, message))) => {
                self.error = Some(format!("{}: {message}", path.display()));
                self.receiver = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("The loading operation ended unexpectedly.".to_owned());
                self.receiver = None;
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let loading = self.receiver.is_some();
            ui.add_enabled_ui(!loading, |ui| {
                if ui.button("Open PES file…").clicked() {
                    self.open_file();
                }
            });

            ui.separator();
            ui.selectable_value(&mut self.mode, ViewMode::Lines, "Line View");
            ui.selectable_value(&mut self.mode, ViewMode::Thread, "Thread View");

            ui.separator();
            if ui
                .add_enabled(self.pattern.is_some(), egui::Button::new("Fit to Pattern"))
                .clicked()
            {
                self.fit_pending = true;
            }

            let colors_label = if self.show_colors {
                "Hide Colors"
            } else {
                "Show Colors"
            };
            if ui
                .add_enabled(self.pattern.is_some(), egui::Button::new(colors_label))
                .clicked()
            {
                self.show_colors = !self.show_colors;
            }

            let grid_label = if self.show_grid {
                "Hide Grid"
            } else {
                "Show Grid"
            };
            if ui
                .add_enabled(self.pattern.is_some(), egui::Button::new(grid_label))
                .clicked()
            {
                self.show_grid = !self.show_grid;
            }

            if loading {
                ui.add_space(8.0);
                ui.spinner();
                ui.label("File is loading…");
            }
        });

        if let Some(loaded) = &self.pattern {
            ui.horizontal(|ui| {
                ui.label(RichText::new(loaded.path.display().to_string()).strong());
                ui.label(format!("{} stitches", loaded.pattern.stitch_count));
                ui.label(format!(
                    "{} color sections",
                    loaded.pattern.color_section_count
                ));
            });
        }

        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(180, 35, 35), error);
        }
    }

    fn color_panel(&self, ui: &mut Ui) {
        ui.heading("Used Colors");
        ui.separator();

        let Some(loaded) = &self.pattern else {
            ui.label("No PES file opened yet.");
            return;
        };

        let mut stitch_counts = BTreeMap::<usize, usize>::new();
        for movement in &loaded.pattern.movements {
            if movement.kind == MovementKind::Stitch {
                *stitch_counts.entry(movement.color_index).or_default() += 1;
            }
        }

        if stitch_counts.is_empty() {
            ui.label("No used colors found.");
            return;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (color_index, stitch_count) in stitch_counts {
                    let color = loaded
                        .pattern
                        .colors
                        .get(color_index)
                        .map_or(Color32::DARK_GRAY, |color| {
                            Color32::from_rgb(color.r, color.g, color.b)
                        });

                    ui.horizontal(|ui| {
                        let (swatch_rect, swatch_response) =
                            ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                        swatch_response.on_hover_text(format!(
                            "RGB({}, {}, {})",
                            color.r(),
                            color.g(),
                            color.b()
                        ));
                        ui.painter().rect(
                            swatch_rect,
                            3.0,
                            color,
                            Stroke::new(1.0, Color32::from_rgb(90, 90, 90)),
                            egui::StrokeKind::Inside,
                        );
                        ui.label(format!(
                            "Color {}\n{stitch_count} stitches",
                            color_index + 1
                        ));
                    });
                    ui.add_space(4.0);
                }
            });
    }

    fn drawing_area(&mut self, ui: &mut Ui) {
        let available = ui.available_size();
        let (canvas_response, painter) = ui.allocate_painter(available, Sense::click_and_drag());
        let canvas = canvas_response.rect;
        let plot = Rect::from_min_max(
            Pos2::new(canvas.left() + RULER_WIDTH, canvas.top() + RULER_HEIGHT),
            canvas.max,
        );

        painter.rect_filled(canvas, 0.0, Color32::from_rgb(248, 248, 246));
        painter.rect_stroke(
            canvas,
            0.0,
            Stroke::new(1.0, Color32::from_rgb(210, 210, 205)),
            egui::StrokeKind::Inside,
        );

        let Some(loaded) = &self.pattern else {
            let message = if self.receiver.is_some() {
                "File is loading…"
            } else {
                "Open a PES file to display the pattern."
            };
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(18.0),
                Color32::from_rgb(110, 110, 105),
            );
            return;
        };

        if self.fit_pending {
            self.viewport.fit_to(loaded.pattern.bounds, plot);
            self.fit_pending = false;
        }

        if canvas_response.dragged_by(egui::PointerButton::Primary)
            || canvas_response.dragged_by(egui::PointerButton::Middle)
        {
            self.viewport.pan(canvas_response.drag_delta());
        }

        if canvas_response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.0
                && let Some(pointer) = canvas_response.hover_pos()
            {
                let factor = (scroll / 180.0).exp();
                self.viewport.zoom_at(factor, pointer);
            }
        }

        let thread_mode = self.mode == ViewMode::Thread;
        let line_width = if thread_mode {
            self.viewport.scaled_width(0.75).max(2.6)
        } else {
            self.viewport.scaled_width(0.12).clamp(0.7, 1.2)
        };

        if self.show_grid {
            paint_grid(&painter, plot, self.viewport, loaded.pattern.bounds);
        }

        for movement in &loaded.pattern.movements {
            if thread_mode && movement.kind == MovementKind::Jump {
                continue;
            }

            let from = self.viewport.to_screen(movement.from);
            let to = self.viewport.to_screen(movement.to);
            let color = loaded
                .pattern
                .colors
                .get(movement.color_index)
                .map_or(Color32::DARK_GRAY, |color| {
                    Color32::from_rgb(color.r, color.g, color.b)
                });

            match (movement.kind, thread_mode) {
                (MovementKind::Jump, false) => {
                    paint_dashed_line(
                        &painter,
                        from,
                        to,
                        Color32::from_rgb(135, 135, 135),
                        line_width,
                    );
                }
                (MovementKind::Stitch, false) => {
                    painter.line_segment([from, to], Stroke::new(line_width, color));
                }
                (MovementKind::Stitch, true) => {
                    painter.line_segment([from, to], Stroke::new(line_width, color));
                    let radius = line_width * 0.5;
                    painter.circle_filled(from, radius, color);
                    painter.circle_filled(to, radius, color);
                }
                (MovementKind::Jump, true) => unreachable!(),
            }
        }

        paint_rulers(&painter, canvas, plot, self.viewport, loaded.pattern.bounds);
    }
}

impl eframe::App for StitchViewApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.handle_dropped_files(ui);

        if self.receiver.is_some() {
            ui.ctx().request_repaint();
        }

        egui::Panel::top("controls").show(ui, |ui| self.top_bar(ui));
        if self.show_colors {
            egui::Panel::right("used-colors")
                .default_size(220.0)
                .show(ui, |ui| self.color_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| self.drawing_area(ui));

        self.poll_load();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(SHOW_COLORS_STORAGE_KEY, self.show_colors.to_string());
        storage.set_string(SHOW_GRID_STORAGE_KEY, self.show_grid.to_string());
    }
}

fn is_pes_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pes"))
}

fn paint_rulers(
    painter: &egui::Painter,
    canvas: Rect,
    plot: Rect,
    viewport: Viewport,
    bounds: crate::model::PatternBounds,
) {
    let background = Color32::from_rgb(238, 238, 234);
    let border = Color32::from_rgb(190, 190, 185);
    let ink = Color32::from_rgb(70, 70, 65);
    let font = egui::FontId::monospace(10.0);
    let top_ruler = Rect::from_min_max(
        Pos2::new(plot.left(), canvas.top()),
        Pos2::new(plot.right(), plot.top()),
    );
    let left_ruler = Rect::from_min_max(
        Pos2::new(canvas.left(), plot.top()),
        Pos2::new(plot.left(), plot.bottom()),
    );
    let corner = Rect::from_min_max(canvas.min, plot.min);

    painter.rect_filled(top_ruler, 0.0, background);
    painter.rect_filled(left_ruler, 0.0, background);
    painter.rect_filled(corner, 0.0, background);
    painter.rect_stroke(
        corner,
        0.0,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        corner.center(),
        egui::Align2::CENTER_CENTER,
        "mm",
        font.clone(),
        ink,
    );

    let step_mm = nice_ruler_step_mm(viewport.scaled_width(PATTERN_UNITS_PER_MM), 70.0);
    let width_mm = bounds.width() / PATTERN_UNITS_PER_MM;
    let height_mm = bounds.height() / PATTERN_UNITS_PER_MM;
    let mut x_mm = 0.0;
    while x_mm <= width_mm + step_mm * 0.01 {
        let x = bounds.min_x + x_mm * PATTERN_UNITS_PER_MM;
        let screen_x = viewport
            .to_screen(crate::model::PatternPoint { x, y: 0.0 })
            .x;
        if screen_x >= plot.left() && screen_x <= plot.right() {
            painter.line_segment(
                [
                    Pos2::new(screen_x, plot.top() - 7.0),
                    Pos2::new(screen_x, plot.top()),
                ],
                Stroke::new(1.0, ink),
            );
            if (width_mm - x_mm) > 0.001
                && (viewport.scaled_width((width_mm - x_mm) * PATTERN_UNITS_PER_MM)) >= 22.0
            {
                painter.text(
                    Pos2::new(screen_x + 2.0, canvas.top() + 4.0),
                    egui::Align2::LEFT_TOP,
                    format_mm(x_mm),
                    font.clone(),
                    ink,
                );
            }
        }
        x_mm += step_mm;
    }

    let mut y_mm = 0.0;
    while y_mm <= height_mm + step_mm * 0.01 {
        let y = bounds.max_y - y_mm * PATTERN_UNITS_PER_MM;
        let screen_y = viewport
            .to_screen(crate::model::PatternPoint { x: 0.0, y })
            .y;
        if screen_y >= plot.top() && screen_y <= plot.bottom() {
            painter.line_segment(
                [
                    Pos2::new(plot.left() - 7.0, screen_y),
                    Pos2::new(plot.left(), screen_y),
                ],
                Stroke::new(1.0, ink),
            );
            if (height_mm - y_mm) > 0.001
                && viewport.scaled_width((height_mm - y_mm) * PATTERN_UNITS_PER_MM) >= 22.0
            {
                painter.text(
                    Pos2::new(plot.left() - 3.0, screen_y + 2.0),
                    egui::Align2::RIGHT_TOP,
                    format_mm(y_mm),
                    font.clone(),
                    ink,
                );
            }
        }
        y_mm += step_mm;
    }

    paint_ruler_end(
        painter,
        plot,
        viewport
            .to_screen(crate::model::PatternPoint {
                x: bounds.max_x,
                y: bounds.min_y,
            })
            .x,
        format!("{} mm", format_dimension_mm(width_mm)),
        true,
    );
    paint_ruler_end(
        painter,
        plot,
        viewport
            .to_screen(crate::model::PatternPoint {
                x: bounds.min_x,
                y: bounds.min_y,
            })
            .y,
        format!("{} mm", format_dimension_mm(height_mm)),
        false,
    );

    painter.line_segment(
        [Pos2::new(plot.left(), canvas.top()), plot.left_top()],
        Stroke::new(1.0, border),
    );
    painter.line_segment(
        [Pos2::new(canvas.left(), plot.top()), plot.left_top()],
        Stroke::new(1.0, border),
    );
}

fn paint_ruler_end(
    painter: &egui::Painter,
    plot: Rect,
    position: f32,
    label: String,
    horizontal: bool,
) {
    let ink = Color32::from_rgb(45, 45, 42);
    let font = egui::FontId::monospace(10.0);
    let stroke = Stroke::new(1.5, ink);

    if horizontal {
        if !(plot.left()..=plot.right()).contains(&position) {
            return;
        }
        painter.line_segment(
            [
                Pos2::new(position, plot.top() - 12.0),
                Pos2::new(position, plot.top()),
            ],
            stroke,
        );
        painter.text(
            Pos2::new(position - 2.0, plot.top() - 16.0),
            egui::Align2::RIGHT_BOTTOM,
            label,
            font,
            ink,
        );
    } else {
        if !(plot.top()..=plot.bottom()).contains(&position) {
            return;
        }
        painter.line_segment(
            [
                Pos2::new(plot.left() - 12.0, position),
                Pos2::new(plot.left(), position),
            ],
            stroke,
        );
        painter.text(
            Pos2::new(plot.left() - 2.0, position + 14.0),
            egui::Align2::RIGHT_BOTTOM,
            label,
            font,
            ink,
        );
    }
}

fn paint_grid(
    painter: &egui::Painter,
    plot: Rect,
    viewport: Viewport,
    bounds: crate::model::PatternBounds,
) {
    let major_step_mm = nice_ruler_step_mm(viewport.scaled_width(PATTERN_UNITS_PER_MM), 70.0);
    let minor_step_mm = major_step_mm / 5.0;
    let step = minor_step_mm * PATTERN_UNITS_PER_MM;
    let world_top_left = viewport.to_world(plot.left_top());
    let world_bottom_right = viewport.to_world(plot.right_bottom());
    let minor_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 130, 135, 36));
    let major_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 105, 110, 65));

    let origin_x = bounds.min_x;
    let origin_y = bounds.max_y;
    let first_x = ((world_top_left.x - origin_x) / step).floor() as i64;
    let last_x = ((world_bottom_right.x - origin_x) / step).ceil() as i64;
    for index in first_x..=last_x {
        let x = origin_x + index as f32 * step;
        let screen_x = viewport
            .to_screen(crate::model::PatternPoint { x, y: origin_y })
            .x;
        if screen_x < plot.left() || screen_x > plot.right() {
            continue;
        }
        let stroke = if index.rem_euclid(5) == 0 {
            major_stroke
        } else {
            minor_stroke
        };
        painter.line_segment(
            [
                Pos2::new(screen_x, plot.top()),
                Pos2::new(screen_x, plot.bottom()),
            ],
            stroke,
        );
    }

    let first_y = ((world_top_left.y - origin_y) / step).floor() as i64;
    let last_y = ((world_bottom_right.y - origin_y) / step).ceil() as i64;
    for index in first_y..=last_y {
        let y = origin_y + index as f32 * step;
        let screen_y = viewport
            .to_screen(crate::model::PatternPoint { x: origin_x, y })
            .y;
        if screen_y < plot.top() || screen_y > plot.bottom() {
            continue;
        }
        let stroke = if index.rem_euclid(5) == 0 {
            major_stroke
        } else {
            minor_stroke
        };
        painter.line_segment(
            [
                Pos2::new(plot.left(), screen_y),
                Pos2::new(plot.right(), screen_y),
            ],
            stroke,
        );
    }
}

fn nice_ruler_step_mm(pixels_per_mm: f32, target_pixels: f32) -> f32 {
    let raw = (target_pixels / pixels_per_mm.max(f32::EPSILON)).max(0.001);
    let magnitude = 10.0_f32.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let factor = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    factor * magnitude
}

fn format_mm(value: f32) -> String {
    let absolute = value.abs();
    if absolute < 0.05 {
        "0".to_owned()
    } else if absolute < 10.0 && value.fract().abs() > 0.001 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    }
}

fn format_dimension_mm(value: f32) -> String {
    if (value.fract().abs() < 0.0001) || (value - value.round()).abs() < 0.0001 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

fn paint_dashed_line(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    let vector = to - from;
    let length = vector.length();
    if length <= f32::EPSILON {
        return;
    }

    let dash = 5.0;
    let gap = 4.0;
    let direction = vector / length;
    let mut distance = 0.0;
    while distance < length {
        let end_distance = (distance + dash).min(length);
        painter.line_segment(
            [from + direction * distance, from + direction * end_distance],
            Stroke::new(width, color),
        );
        distance += dash + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::{format_dimension_mm, nice_ruler_step_mm};

    #[test]
    fn chooses_readable_ruler_step() {
        assert_eq!(nice_ruler_step_mm(2.0, 70.0), 50.0);
        assert_eq!(nice_ruler_step_mm(10.0, 70.0), 10.0);
    }

    #[test]
    fn formats_exact_end_dimension() {
        assert_eq!(format_dimension_mm(125.0), "125");
        assert_eq!(format_dimension_mm(125.4), "125.4");
    }
}
