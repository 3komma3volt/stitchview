#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovementKind {
    Stitch,
    Jump,
}

#[derive(Clone, Copy, Debug)]
pub struct Movement {
    pub from: PatternPoint,
    pub to: PatternPoint,
    pub kind: MovementKind,
    pub color_index: usize,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct ColorRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct PatternBounds {
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
}

impl PatternBounds {
    pub fn center(self) -> PatternPoint {
        PatternPoint {
            x: (self.min_x + self.max_x) * 0.5,
            y: (self.min_y + self.max_y) * 0.5,
        }
    }

    pub fn width(self) -> f32 {
        self.max_x - self.min_x
    }

    pub fn height(self) -> f32 {
        self.max_y - self.min_y
    }
}

#[derive(Clone, Debug)]
pub struct EmbroideryPattern {
    pub movements: Vec<Movement>,
    pub colors: Vec<ColorRgb>,
    pub bounds: PatternBounds,
    pub stitch_count: usize,
    pub color_section_count: usize,
}
