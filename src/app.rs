use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::model::{EmbroideryPattern, MovementKind};
use crate::parser::{EmbroideryParser, RustitchEmbroideryParser};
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
const DARK_BACKGROUND_STORAGE_KEY: &str = "stitchview.dark_background";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NavigationDirection {
    Previous,
    Next,
}

#[derive(Clone, Copy)]
struct CanvasPalette {
    background: Color32,
    ruler_background: Color32,
    border: Color32,
    ink: Color32,
    placeholder: Color32,
    jump: Color32,
    minor_grid: Color32,
    major_grid: Color32,
}

fn canvas_palette(dark: bool) -> CanvasPalette {
    if dark {
        CanvasPalette {
            background: Color32::from_rgb(28, 30, 32),
            ruler_background: Color32::from_rgb(40, 43, 46),
            border: Color32::from_rgb(82, 86, 90),
            ink: Color32::from_rgb(220, 222, 218),
            placeholder: Color32::from_rgb(160, 164, 160),
            jump: Color32::from_rgb(155, 160, 165),
            minor_grid: Color32::from_rgba_unmultiplied(180, 190, 195, 34),
            major_grid: Color32::from_rgba_unmultiplied(200, 210, 215, 64),
        }
    } else {
        CanvasPalette {
            background: Color32::from_rgb(248, 248, 246),
            ruler_background: Color32::from_rgb(238, 238, 234),
            border: Color32::from_rgb(190, 190, 185),
            ink: Color32::from_rgb(70, 70, 65),
            placeholder: Color32::from_rgb(110, 110, 105),
            jump: Color32::from_rgb(135, 135, 135),
            minor_grid: Color32::from_rgba_unmultiplied(120, 130, 135, 36),
            major_grid: Color32::from_rgba_unmultiplied(90, 105, 110, 65),
        }
    }
}

#[derive(Default)]
struct FileNavigation {
    files: Vec<PathBuf>,
    current: Option<usize>,
}

impl FileNavigation {
    fn set_path(&mut self, path: &Path) {
        self.files =
            neighboring_embroidery_files(path).unwrap_or_else(|_| vec![path.to_path_buf()]);
        self.current = self
            .files
            .iter()
            .position(|candidate| candidate == path || candidate.file_name() == path.file_name())
            .or_else(|| {
                self.files.push(path.to_path_buf());
                self.files.sort_by(compare_file_names);
                self.files.iter().position(|candidate| candidate == path)
            });
    }

    fn neighbor(&self, direction: NavigationDirection) -> Option<PathBuf> {
        let current = self.current?;
        let neighbor = match direction {
            NavigationDirection::Previous => current.checked_sub(1)?,
            NavigationDirection::Next => current.checked_add(1)?,
        };
        self.files.get(neighbor).cloned()
    }

    fn position(&self) -> Option<(PathBuf, usize, usize)> {
        let current = self.current?;
        Some((
            self.files.get(current)?.clone(),
            current + 1,
            self.files.len(),
        ))
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum ColorIdentity {
    Parsed(crate::model::ColorRgb),
    Missing(usize),
}

#[derive(Debug, PartialEq, Eq)]
struct UsedColor {
    identity: ColorIdentity,
    color: Color32,
    first_color_index: usize,
    stitch_count: usize,
}

#[derive(Default)]
struct ColorDisplayState {
    hidden: HashSet<ColorIdentity>,
    hovered: Option<ColorIdentity>,
}

impl ColorDisplayState {
    fn toggle(&mut self, identity: ColorIdentity) {
        if !self.hidden.remove(&identity) {
            self.hidden.insert(identity);
        }
    }

    fn is_hidden(&self, identity: ColorIdentity) -> bool {
        self.hidden.contains(&identity)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ColorEntryStyle {
    text_color: Color32,
    strikethrough: bool,
}

#[derive(Default)]
pub struct StitchViewApp {
    pattern: Option<LoadedPattern>,
    error: Option<String>,
    receiver: Option<Receiver<LoadResult>>,
    loading_path: Option<PathBuf>,
    file_navigation: FileNavigation,
    viewport: Viewport,
    mode: ViewMode,
    fit_pending: bool,
    show_colors: bool,
    show_grid: bool,
    dark_background: bool,
    color_display: ColorDisplayState,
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
            dark_background: storage
                .and_then(|storage| storage.get_string(DARK_BACKGROUND_STORAGE_KEY))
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
            .add_filter("Embroidery files", &["pes", "jef", "vp3"])
            .pick_file()
        else {
            return;
        };

        self.load_path(path);
    }

    fn load_path(&mut self, path: PathBuf) {
        if !is_supported_file(&path) {
            self.error = Some(format!(
                "{} is not a supported embroidery file.",
                path.display()
            ));
            return;
        }

        if self.loading_path.as_ref() == Some(&path) {
            return;
        }
        if self
            .pattern
            .as_ref()
            .is_some_and(|loaded| self.receiver.is_none() && loaded.path == path)
        {
            self.file_navigation.set_path(&path);
            self.error = None;
            return;
        }

        self.file_navigation.set_path(&path);
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        self.loading_path = Some(path.clone());
        self.error = None;

        thread::spawn(move || {
            let result = std::fs::read(&path)
                .map_err(|error| (path.clone(), format!("The file could not be read: {error}")))
                .and_then(|data| {
                    RustitchEmbroideryParser
                        .parse(&path, &data)
                        .map(|pattern| LoadedPattern {
                            path: path.clone(),
                            pattern,
                        })
                        .map_err(|error| {
                            (
                                path.clone(),
                                format!("The embroidery file could not be processed: {error}"),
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

        if let Some(path) = paths.into_iter().find(|path| is_supported_file(path)) {
            self.load_path(path);
        } else if let Some(path) = ui.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        }) {
            self.error = Some(format!(
                "{} is not supported. Please drop a PES, JEF, or VP3 file.",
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
                self.color_display = ColorDisplayState::default();
                self.receiver = None;
                self.loading_path = None;
                self.fit_pending = true;
            }
            Ok(Err((path, message))) => {
                self.error = Some(format!("{}: {message}", path.display()));
                self.receiver = None;
                self.loading_path = None;
                if let Some(loaded) = &self.pattern {
                    self.file_navigation.set_path(&loaded.path);
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("The loading operation ended unexpectedly.".to_owned());
                self.receiver = None;
                self.loading_path = None;
                if let Some(loaded) = &self.pattern {
                    self.file_navigation.set_path(&loaded.path);
                }
            }
        }
    }

    fn navigate(&mut self, direction: NavigationDirection) {
        if self.receiver.is_some() {
            return;
        }

        if let Some(path) = self.file_navigation.neighbor(direction) {
            self.load_path(path);
        }
    }

    fn handle_navigation_keys(&mut self, ui: &Ui) {
        if self.receiver.is_some() || ui.ctx().egui_wants_keyboard_input() {
            return;
        }

        let direction = ui.input_mut(|input| {
            navigation_direction(
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
                false,
            )
        });
        if let Some(direction) = direction {
            self.navigate(direction);
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let loading = self.receiver.is_some();
            ui.add_enabled_ui(!loading, |ui| {
                if ui.button("Open embroidery file…").clicked() {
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

            let background_label = if self.dark_background {
                "Light Background"
            } else {
                "Dark Background"
            };
            if ui.button(background_label).clicked() {
                self.dark_background = !self.dark_background;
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

    fn color_panel(&mut self, ui: &mut Ui) {
        ui.heading("Used Colors");
        ui.separator();

        let Some(loaded) = &self.pattern else {
            ui.label("No embroidery file opened yet.");
            return;
        };

        let used_colors = grouped_used_colors(&loaded.pattern);

        if used_colors.is_empty() {
            ui.label("No used colors found.");
            return;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for used_color in used_colors {
                    let row = ui.horizontal(|ui| {
                        let (swatch_rect, swatch_response) =
                            ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::hover());
                        swatch_response.on_hover_text(format!(
                            "RGB({}, {}, {})",
                            used_color.color.r(),
                            used_color.color.g(),
                            used_color.color.b()
                        ));
                        ui.painter().rect(
                            swatch_rect,
                            3.0,
                            used_color.color,
                            Stroke::new(1.0, Color32::from_rgb(90, 90, 90)),
                            egui::StrokeKind::Inside,
                        );
                        let style = color_entry_style(
                            &self.color_display,
                            used_color.identity,
                            ui.visuals().text_color(),
                        );
                        let mut text = RichText::new(format!(
                            "Color {}\n{} stitches",
                            used_color.first_color_index + 1,
                            used_color.stitch_count
                        ))
                        .color(style.text_color);
                        if style.strikethrough {
                            text = text.strikethrough();
                        }
                        ui.label(text);
                    });
                    let response = ui.interact(
                        row.response.rect,
                        ui.make_persistent_id(("used-color", used_color.identity)),
                        Sense::click(),
                    );
                    if response.clicked() {
                        self.color_display.toggle(used_color.identity);
                    }
                    if response.hovered() {
                        self.color_display.hovered = Some(used_color.identity);
                    }
                    ui.add_space(4.0);
                }
            });
    }

    fn bottom_bar(&mut self, ui: &mut Ui) {
        let loading = self.receiver.is_some();
        let previous = self.file_navigation.neighbor(NavigationDirection::Previous);
        let next = self.file_navigation.neighbor(NavigationDirection::Next);
        let position = self.file_navigation.position();
        let mut direction_clicked = None;

        ui.columns(3, |columns| {
            columns[0].with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !loading && previous.is_some(),
                        egui::Button::new("Previous file"),
                    )
                    .clicked()
                {
                    direction_clicked = Some(NavigationDirection::Previous);
                }
            });
            columns[1].vertical_centered(|ui| {
                if let Some((path, current, total)) = position {
                    let filename = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    ui.label(format!("{filename} ({current} of {total})"));
                } else {
                    ui.label("No file open");
                }
            });
            columns[2].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!loading && next.is_some(), egui::Button::new("Next file"))
                    .clicked()
                {
                    direction_clicked = Some(NavigationDirection::Next);
                }
            });
        });

        if let Some(direction) = direction_clicked {
            self.navigate(direction);
        }
    }

    fn drawing_area(&mut self, ui: &mut Ui) {
        let available = ui.available_size();
        let (canvas_response, painter) = ui.allocate_painter(available, Sense::click_and_drag());
        let canvas = canvas_response.rect;
        let plot = Rect::from_min_max(
            Pos2::new(canvas.left() + RULER_WIDTH, canvas.top() + RULER_HEIGHT),
            canvas.max,
        );

        let palette = canvas_palette(self.dark_background);
        painter.rect_filled(canvas, 0.0, palette.background);
        painter.rect_stroke(
            canvas,
            0.0,
            Stroke::new(1.0, palette.border),
            egui::StrokeKind::Inside,
        );

        let Some(loaded) = &self.pattern else {
            let message = if self.receiver.is_some() {
                "File is loading…"
            } else {
                "Open an embroidery file to display the pattern."
            };
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                message,
                egui::FontId::proportional(18.0),
                palette.placeholder,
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
            paint_grid(
                &painter,
                plot,
                self.viewport,
                loaded.pattern.bounds,
                palette,
            );
        }

        for movement in &loaded.pattern.movements {
            if thread_mode && movement.kind == MovementKind::Jump {
                continue;
            }

            let from = self.viewport.to_screen(movement.from);
            let to = self.viewport.to_screen(movement.to);

            match (movement.kind, thread_mode) {
                (MovementKind::Jump, false) => {
                    paint_dashed_line(&painter, from, to, palette.jump, line_width);
                }
                (MovementKind::Stitch, false) => {
                    let Some(color) = rendered_stitch_color(
                        &loaded.pattern,
                        movement.color_index,
                        &self.color_display,
                    ) else {
                        continue;
                    };
                    painter.line_segment([from, to], Stroke::new(line_width, color));
                }
                (MovementKind::Stitch, true) => {
                    let Some(color) = rendered_stitch_color(
                        &loaded.pattern,
                        movement.color_index,
                        &self.color_display,
                    ) else {
                        continue;
                    };
                    paint_thread_stitch(&painter, from, to, color, line_width);
                }
                (MovementKind::Jump, true) => unreachable!(),
            }
        }

        paint_rulers(
            &painter,
            canvas,
            plot,
            self.viewport,
            loaded.pattern.bounds,
            palette,
        );
    }
}

impl eframe::App for StitchViewApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.handle_dropped_files(ui);
        self.color_display.hovered = None;

        if self.receiver.is_some() {
            ui.ctx().request_repaint();
        }

        egui::Panel::top("controls").show(ui, |ui| self.top_bar(ui));
        if self.show_colors {
            egui::Panel::right("used-colors")
                .default_size(220.0)
                .show(ui, |ui| self.color_panel(ui));
        }
        egui::Panel::bottom("file-navigation").show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| self.drawing_area(ui));

        self.handle_navigation_keys(ui);
        self.poll_load();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(SHOW_COLORS_STORAGE_KEY, self.show_colors.to_string());
        storage.set_string(SHOW_GRID_STORAGE_KEY, self.show_grid.to_string());
        storage.set_string(
            DARK_BACKGROUND_STORAGE_KEY,
            self.dark_background.to_string(),
        );
    }
}

fn is_supported_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["pes", "jef", "vp3"]
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

fn neighboring_embroidery_files(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut files = std::fs::read_dir(parent)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_supported_file(path))
        .collect::<Vec<_>>();
    files.sort_by(compare_file_names);
    Ok(files)
}

fn compare_file_names(left: &PathBuf, right: &PathBuf) -> Ordering {
    let left_name = left.file_name().unwrap_or_default().to_string_lossy();
    let right_name = right.file_name().unwrap_or_default().to_string_lossy();
    left_name
        .to_lowercase()
        .cmp(&right_name.to_lowercase())
        .then_with(|| left_name.cmp(&right_name))
        .then_with(|| left.cmp(right))
}

fn navigation_direction(
    previous_pressed: bool,
    next_pressed: bool,
    text_input_focused: bool,
) -> Option<NavigationDirection> {
    if text_input_focused {
        None
    } else if previous_pressed {
        Some(NavigationDirection::Previous)
    } else if next_pressed {
        Some(NavigationDirection::Next)
    } else {
        None
    }
}

fn grouped_used_colors(pattern: &EmbroideryPattern) -> Vec<UsedColor> {
    let mut positions = HashMap::<ColorIdentity, usize>::new();
    let mut used_colors = Vec::<UsedColor>::new();

    for movement in &pattern.movements {
        if movement.kind != MovementKind::Stitch {
            continue;
        }

        let identity = pattern
            .colors
            .get(movement.color_index)
            .copied()
            .map(ColorIdentity::Parsed)
            .unwrap_or(ColorIdentity::Missing(movement.color_index));
        if let Some(position) = positions.get(&identity) {
            used_colors[*position].stitch_count += 1;
            continue;
        }

        let color = pattern
            .colors
            .get(movement.color_index)
            .map_or(Color32::DARK_GRAY, |color| {
                Color32::from_rgb(color.r, color.g, color.b)
            });
        positions.insert(identity, used_colors.len());
        used_colors.push(UsedColor {
            identity,
            color,
            first_color_index: movement.color_index,
            stitch_count: 1,
        });
    }

    used_colors
}

fn color_identity(pattern: &EmbroideryPattern, color_index: usize) -> ColorIdentity {
    pattern
        .colors
        .get(color_index)
        .copied()
        .map(ColorIdentity::Parsed)
        .unwrap_or(ColorIdentity::Missing(color_index))
}

fn color_entry_style(
    display: &ColorDisplayState,
    identity: ColorIdentity,
    normal_text_color: Color32,
) -> ColorEntryStyle {
    let hidden = display.is_hidden(identity);
    ColorEntryStyle {
        text_color: if hidden {
            Color32::GRAY
        } else {
            normal_text_color
        },
        strikethrough: hidden,
    }
}

fn rendered_stitch_color(
    pattern: &EmbroideryPattern,
    color_index: usize,
    display: &ColorDisplayState,
) -> Option<Color32> {
    let identity = color_identity(pattern, color_index);
    if display.is_hidden(identity) {
        return None;
    }

    let color = pattern
        .colors
        .get(color_index)
        .map_or(Color32::DARK_GRAY, |color| {
            Color32::from_rgb(color.r, color.g, color.b)
        });
    if display.hovered.is_some_and(|hovered| hovered != identity) {
        Some(color.gamma_multiply(0.22))
    } else {
        Some(color)
    }
}

fn paint_rulers(
    painter: &egui::Painter,
    canvas: Rect,
    plot: Rect,
    viewport: Viewport,
    bounds: crate::model::PatternBounds,
    palette: CanvasPalette,
) {
    let background = palette.ruler_background;
    let border = palette.border;
    let ink = palette.ink;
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
        ink,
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
        ink,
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
    ink: Color32,
) {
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
    palette: CanvasPalette,
) {
    let major_step_mm = nice_ruler_step_mm(viewport.scaled_width(PATTERN_UNITS_PER_MM), 70.0);
    let minor_step_mm = major_step_mm / 5.0;
    let step = minor_step_mm * PATTERN_UNITS_PER_MM;
    let world_top_left = viewport.to_world(plot.left_top());
    let world_bottom_right = viewport.to_world(plot.right_bottom());
    let minor_stroke = Stroke::new(1.0, palette.minor_grid);
    let major_stroke = Stroke::new(1.0, palette.major_grid);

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

fn paint_thread_stitch(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    let shadow_offset = egui::vec2(width * 0.16, width * 0.2);
    paint_rounded_stitch(
        painter,
        from + shadow_offset,
        to + shadow_offset,
        blend_color(color, Color32::BLACK, 0.62),
        width * 1.06,
    );

    paint_rounded_stitch(
        painter,
        from,
        to,
        blend_color(color, Color32::BLACK, 0.3),
        width,
    );
    paint_rounded_stitch(painter, from, to, color, width * 0.76);

    let highlight_width = width * 0.2;
    if highlight_width >= 0.35 {
        let vector = to - from;
        let highlight_offset = if vector.length_sq() > f32::EPSILON {
            egui::vec2(-vector.y, vector.x).normalized() * width * 0.14
        } else {
            egui::vec2(-width * 0.1, -width * 0.1)
        };
        paint_rounded_stitch(
            painter,
            from + highlight_offset,
            to + highlight_offset,
            blend_color(color, Color32::WHITE, 0.42),
            highlight_width,
        );
    }
}

fn paint_rounded_stitch(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    painter.line_segment([from, to], Stroke::new(width, color));
    let radius = width * 0.5;
    painter.circle_filled(from, radius, color);
    painter.circle_filled(to, radius, color);
}

fn blend_color(base: Color32, target: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |base: u8, target: u8| {
        (f32::from(base) + (f32::from(target) - f32::from(base)) * amount).round() as u8
    };
    Color32::from_rgba_unmultiplied(
        blend(base.r(), target.r()),
        blend(base.g(), target.g()),
        blend(base.b(), target.b()),
        base.a(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        ColorDisplayState, FileNavigation, NavigationDirection, blend_color, color_entry_style,
        color_identity, format_dimension_mm, grouped_used_colors, is_supported_file,
        navigation_direction, nice_ruler_step_mm, rendered_stitch_color,
    };
    use crate::model::{
        ColorRgb, EmbroideryPattern, Movement, MovementKind, PatternBounds, PatternPoint,
    };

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

    #[test]
    fn recognizes_all_supported_embroidery_extensions() {
        assert!(is_supported_file(&PathBuf::from("design.pes")));
        assert!(is_supported_file(&PathBuf::from("design.JEF")));
        assert!(is_supported_file(&PathBuf::from("design.vP3")));
        assert!(!is_supported_file(&PathBuf::from("design.dst")));
    }

    #[test]
    fn finds_previous_and_next_files_without_wrapping() {
        let navigation = FileNavigation {
            files: ["a.pes", "b.pes", "c.pes"]
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            current: Some(1),
        };

        assert_eq!(
            navigation.neighbor(NavigationDirection::Previous),
            Some(PathBuf::from("a.pes"))
        );
        assert_eq!(
            navigation.neighbor(NavigationDirection::Next),
            Some(PathBuf::from("c.pes"))
        );

        let first = FileNavigation {
            current: Some(0),
            ..navigation
        };
        assert_eq!(first.neighbor(NavigationDirection::Previous), None);
        let last = FileNavigation {
            files: vec![
                PathBuf::from("a.pes"),
                PathBuf::from("b.pes"),
                PathBuf::from("c.pes"),
            ],
            current: Some(2),
        };
        assert_eq!(last.neighbor(NavigationDirection::Next), None);
    }

    #[test]
    fn ignores_navigation_keys_while_text_input_is_focused() {
        assert_eq!(navigation_direction(true, false, true), None);
        assert_eq!(navigation_direction(false, true, true), None);
    }

    #[test]
    fn groups_identical_colors_in_first_seen_order() {
        let pattern = pattern_with_colors(
            vec![
                ColorRgb {
                    r: 10,
                    g: 20,
                    b: 30,
                },
                ColorRgb {
                    r: 40,
                    g: 50,
                    b: 60,
                },
                ColorRgb {
                    r: 10,
                    g: 20,
                    b: 30,
                },
            ],
            &[0, 1, 2, 0],
        );

        let colors = grouped_used_colors(&pattern);

        assert_eq!(colors.len(), 2);
        assert_eq!(colors[0].first_color_index, 0);
        assert_eq!(colors[0].color, eframe::egui::Color32::from_rgb(10, 20, 30));
        assert_eq!(colors[0].stitch_count, 3);
        assert_eq!(colors[1].first_color_index, 1);
        assert_eq!(colors[1].stitch_count, 1);
    }

    #[test]
    fn keeps_distinct_colors_separate() {
        let pattern = pattern_with_colors(
            vec![ColorRgb { r: 1, g: 2, b: 3 }, ColorRgb { r: 1, g: 2, b: 4 }],
            &[0, 1, 0],
        );

        let colors = grouped_used_colors(&pattern);

        assert_eq!(colors.len(), 2);
        assert_eq!(colors[0].color, eframe::egui::Color32::from_rgb(1, 2, 3));
        assert_eq!(colors[0].stitch_count, 2);
        assert_eq!(colors[1].color, eframe::egui::Color32::from_rgb(1, 2, 4));
        assert_eq!(colors[1].stitch_count, 1);
    }

    #[test]
    fn toggles_color_visibility_without_removing_list_entry_or_pattern_data() {
        let pattern = pattern_with_colors(
            vec![ColorRgb { r: 1, g: 2, b: 3 }, ColorRgb { r: 4, g: 5, b: 6 }],
            &[0, 1, 0],
        );
        let used_colors = grouped_used_colors(&pattern);
        let mut display = ColorDisplayState::default();

        display.toggle(used_colors[0].identity);
        assert!(display.is_hidden(used_colors[0].identity));
        assert_eq!(grouped_used_colors(&pattern).len(), 2);
        assert_eq!(
            pattern
                .movements
                .iter()
                .map(|movement| movement.color_index)
                .collect::<Vec<_>>(),
            vec![0, 1, 0]
        );

        display.toggle(used_colors[0].identity);
        assert!(!display.is_hidden(used_colors[0].identity));
    }

    #[test]
    fn styles_hidden_color_entries_as_gray_and_struck_through() {
        let pattern = pattern_with_colors(vec![ColorRgb { r: 1, g: 2, b: 3 }], &[0]);
        let identity = color_identity(&pattern, 0);
        let normal = eframe::egui::Color32::from_rgb(200, 201, 202);
        let mut display = ColorDisplayState::default();

        let visible_style = color_entry_style(&display, identity, normal);
        assert_eq!(visible_style.text_color, normal);
        assert!(!visible_style.strikethrough);

        display.toggle(identity);
        let hidden_style = color_entry_style(&display, identity, normal);
        assert_eq!(hidden_style.text_color, eframe::egui::Color32::GRAY);
        assert!(hidden_style.strikethrough);
    }

    #[test]
    fn highlights_hovered_color_and_dims_other_stitches() {
        let pattern = pattern_with_colors(
            vec![
                ColorRgb {
                    r: 100,
                    g: 120,
                    b: 140,
                },
                ColorRgb {
                    r: 40,
                    g: 60,
                    b: 80,
                },
            ],
            &[0, 1],
        );
        let hovered = color_identity(&pattern, 0);
        let display = ColorDisplayState {
            hovered: Some(hovered),
            ..ColorDisplayState::default()
        };

        assert_eq!(
            rendered_stitch_color(&pattern, 0, &display),
            Some(eframe::egui::Color32::from_rgb(100, 120, 140))
        );
        let dimmed = rendered_stitch_color(&pattern, 1, &display).unwrap();
        assert!(dimmed.r() < 40);
        assert!(dimmed.g() < 60);
        assert!(dimmed.b() < 80);
    }

    #[test]
    fn hidden_stitches_stay_hidden_during_hover_highlighting() {
        let pattern = pattern_with_colors(
            vec![
                ColorRgb {
                    r: 10,
                    g: 20,
                    b: 30,
                },
                ColorRgb {
                    r: 40,
                    g: 50,
                    b: 60,
                },
            ],
            &[0, 1],
        );
        let hidden = color_identity(&pattern, 0);
        let hovered = color_identity(&pattern, 1);
        let mut display = ColorDisplayState::default();
        display.toggle(hidden);
        display.hovered = Some(hovered);

        assert_eq!(rendered_stitch_color(&pattern, 0, &display), None);
        assert_eq!(
            rendered_stitch_color(&pattern, 1, &display),
            Some(eframe::egui::Color32::from_rgb(40, 50, 60))
        );
    }

    #[test]
    fn creates_visible_thread_edge_and_highlight_colors() {
        let thread = eframe::egui::Color32::from_rgb(120, 80, 40);

        let edge = blend_color(thread, eframe::egui::Color32::BLACK, 0.3);
        let highlight = blend_color(thread, eframe::egui::Color32::WHITE, 0.42);

        assert!(edge.r() < thread.r() && edge.g() < thread.g() && edge.b() < thread.b());
        assert!(
            highlight.r() > thread.r() && highlight.g() > thread.g() && highlight.b() > thread.b()
        );
    }

    fn pattern_with_colors(colors: Vec<ColorRgb>, color_indices: &[usize]) -> EmbroideryPattern {
        EmbroideryPattern {
            movements: color_indices
                .iter()
                .enumerate()
                .map(|(index, &color_index)| Movement {
                    from: PatternPoint {
                        x: index as f32,
                        y: 0.0,
                    },
                    to: PatternPoint {
                        x: index as f32 + 1.0,
                        y: 0.0,
                    },
                    kind: MovementKind::Stitch,
                    color_index,
                })
                .collect(),
            colors,
            bounds: PatternBounds {
                min_x: 0.0,
                max_x: color_indices.len() as f32,
                min_y: 0.0,
                max_y: 0.0,
            },
            stitch_count: color_indices.len(),
            color_section_count: color_indices.len(),
        }
    }
}
