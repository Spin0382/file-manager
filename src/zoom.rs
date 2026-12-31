use crate::app::{ICON_SIZE_DEFAULT, ICON_SIZE_MAX, ICON_SIZE_MIN};

pub const ZOOM_STEPS: [f32; 10] = [
    48.0, 56.0, 64.0, 72.0, 80.0, 96.0, 112.0, 128.0, 144.0, 160.0,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomAction {
    In,
    Out,
    Reset,
}

pub fn apply_zoom(current: f32, action: ZoomAction) -> f32 {
    let current = if current.is_finite() {
        current.clamp(ICON_SIZE_MIN, ICON_SIZE_MAX)
    } else {
        ICON_SIZE_DEFAULT
    };
    match action {
        ZoomAction::Reset => ICON_SIZE_DEFAULT,
        ZoomAction::In => ZOOM_STEPS
            .iter()
            .copied()
            .find(|step| *step > current + 0.01)
            .unwrap_or(ICON_SIZE_MAX),
        ZoomAction::Out => ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < current - 0.01)
            .unwrap_or(ICON_SIZE_MIN),
    }
}

pub fn zoom_percent(size: f32) -> u32 {
    ((size / ICON_SIZE_DEFAULT) * 100.0).round() as u32
}

pub fn zoom_label(size: f32) -> String {
    format!("{} %", zoom_percent(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_increase_and_decrease_within_limits() {
        assert_eq!(apply_zoom(96.0, ZoomAction::In), 112.0);
        assert_eq!(apply_zoom(96.0, ZoomAction::Out), 80.0);
        assert_eq!(apply_zoom(48.0, ZoomAction::Out), 48.0);
        assert_eq!(apply_zoom(160.0, ZoomAction::In), 160.0);
        assert_eq!(apply_zoom(48.0, ZoomAction::In), 56.0);
        assert_eq!(apply_zoom(160.0, ZoomAction::Out), 144.0);
    }

    #[test]
    fn reset_returns_to_default_and_handles_invalid_values() {
        assert_eq!(apply_zoom(160.0, ZoomAction::Reset), 96.0);
        assert_eq!(apply_zoom(48.0, ZoomAction::Reset), 96.0);
        assert_eq!(apply_zoom(f32::NAN, ZoomAction::In), 112.0);
        assert_eq!(apply_zoom(10.0, ZoomAction::Out), 48.0);
        assert_eq!(apply_zoom(500.0, ZoomAction::In), 160.0);
    }

    #[test]
    fn arbitrary_sizes_snap_to_next_step() {
        assert_eq!(apply_zoom(100.0, ZoomAction::In), 112.0);
        assert_eq!(apply_zoom(100.0, ZoomAction::Out), 96.0);
        assert_eq!(apply_zoom(96.0, ZoomAction::Reset), 96.0);
    }

    #[test]
    fn label_reports_percentage_of_default() {
        assert_eq!(zoom_percent(96.0), 100);
        assert_eq!(zoom_percent(48.0), 50);
        assert_eq!(zoom_percent(160.0), 167);
        assert_eq!(zoom_label(112.0), "117 %");
    }
}
