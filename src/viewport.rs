use eframe::egui::{Pos2, Rect, Vec2};

use crate::model::{PatternBounds, PatternPoint};

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub scale: f32,
    pub translation: Vec2,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            scale: 1.0,
            translation: Vec2::ZERO,
        }
    }
}

impl Viewport {
    pub fn fit_to(&mut self, bounds: PatternBounds, viewport: Rect) {
        let padding = 32.0;
        let usable_width = (viewport.width() - 2.0 * padding).max(1.0);
        let usable_height = (viewport.height() - 2.0 * padding).max(1.0);
        let width_scale = usable_width / bounds.width().max(1.0);
        let height_scale = usable_height / bounds.height().max(1.0);

        self.scale = width_scale.min(height_scale).clamp(0.001, 100.0);
        let center = bounds.center();
        self.translation = Vec2::new(
            viewport.center().x - center.x * self.scale,
            viewport.center().y - center.y * self.scale,
        );
    }

    pub fn to_screen(self, point: PatternPoint) -> Pos2 {
        Pos2::new(
            point.x * self.scale + self.translation.x,
            point.y * self.scale + self.translation.y,
        )
    }

    pub fn zoom_at(&mut self, factor: f32, screen_point: Pos2) {
        let old_world = self.to_world(screen_point);
        self.scale = (self.scale * factor).clamp(0.001, 1000.0);
        self.translation.x = screen_point.x - old_world.x * self.scale;
        self.translation.y = screen_point.y - old_world.y * self.scale;
    }

    pub fn pan(&mut self, delta: Vec2) {
        self.translation += delta;
    }

    pub fn to_world(self, point: Pos2) -> PatternPoint {
        PatternPoint {
            x: (point.x - self.translation.x) / self.scale,
            y: (point.y - self.translation.y) / self.scale,
        }
    }

    pub fn scaled_width(self, pattern_width: f32) -> f32 {
        self.scale * pattern_width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_pattern_center_to_viewport_center() {
        let mut viewport = Viewport::default();
        let bounds = PatternBounds {
            min_x: -20.0,
            max_x: 20.0,
            min_y: -10.0,
            max_y: 10.0,
        };
        let rect = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(400.0, 300.0));

        viewport.fit_to(bounds, rect);
        let mapped = viewport.to_screen(bounds.center());

        assert!((mapped.x - rect.center().x).abs() < f32::EPSILON);
        assert!((mapped.y - rect.center().y).abs() < f32::EPSILON);
    }

    #[test]
    fn keeps_positive_pec_y_downwards() {
        let viewport = Viewport {
            scale: 2.0,
            translation: Vec2::new(100.0, 50.0),
        };

        let mapped = viewport.to_screen(PatternPoint { x: 5.0, y: 10.0 });

        assert_eq!(mapped, Pos2::new(110.0, 70.0));
    }
}
