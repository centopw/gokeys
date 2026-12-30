//! Where the window opens: on the display the person is looking at.
//!
//! A second display is a second coordinate space, and a window centred on the
//! *primary* one opens where nobody is looking — which reads as "opening does
//! nothing". The menu-bar item that opens it is under the mouse pointer, so the
//! display with the pointer is the display to use. This module is the
//! arithmetic only: no window, no AppKit, so it can be proven on any machine.

/// The window's design size, in points (`tauri.conf.json`).
pub const WIDTH: f64 = 980.0;
pub const HEIGHT: f64 = 720.0;
/// The smallest the window may get, in points (`minWidth`/`minHeight`).
pub const MIN_WIDTH: f64 = 760.0;
pub const MIN_HEIGHT: f64 = 560.0;

/// A rectangle in physical pixels: a display's work area, or the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Whether `point` is on this rectangle.
    fn holds(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && x < self.x + self.width as i32
            && y >= self.y
            && y < self.y + self.height as i32
    }

    fn centre(&self) -> (i32, i32) {
        (
            self.x + self.width as i32 / 2,
            self.y + self.height as i32 / 2,
        )
    }
}

/// Where the window goes: its top-left corner and size, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The place for `window` on `work`, or `None` when it is already on it.
///
/// Already-on-it means the window's centre is on that display: the person put
/// it there, and moving it would be the window ignoring them. Otherwise the
/// window is centred in the work area, shrunk to fit the display when that
/// display is smaller than the design size, and never below the minimum.
///
/// `scale` is the *target* display's own scale factor: a 2× display wants twice
/// the pixels for the same design size, and a window placed with another
/// display's factor would come out half or double.
pub fn placement(window: Rect, work: Rect, scale: f64) -> Option<Place> {
    let (centre_x, centre_y) = window.centre();
    if work.holds(centre_x, centre_y) {
        return None;
    }
    let width = fit(WIDTH, MIN_WIDTH, work.width, scale);
    let height = fit(HEIGHT, MIN_HEIGHT, work.height, scale);
    // Centred, and kept on the display when the minimum is already wider than
    // the work area (a window that is slightly too big beats one off screen).
    let x = work.x + (work.width.saturating_sub(width)) as i32 / 2;
    let y = work.y + (work.height.saturating_sub(height)) as i32 / 2;
    Some(Place {
        x,
        y,
        width,
        height,
    })
}

/// The design size in the target display's pixels, shrunk to its work area but
/// not past the minimum.
fn fit(desired: f64, minimum: f64, room: u32, scale: f64) -> u32 {
    let desired = (desired * scale).round() as u32;
    let minimum = (minimum * scale).round() as u32;
    desired.min(room).max(minimum)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1440×900 display at the origin, minus a 25 px menu bar.
    fn main_display() -> Rect {
        Rect {
            x: 0,
            y: 0,
            width: 1440,
            height: 875,
        }
    }

    #[test]
    fn a_window_already_on_that_display_stays_where_it_is() {
        let window = Rect {
            x: 400,
            y: 100,
            width: 980,
            height: 720,
        };
        assert_eq!(placement(window, main_display(), 1.0), None);
        // Even a window the person dragged half off the edge, as long as its
        // centre is on the display.
        let overhanging = Rect {
            x: -300,
            y: 10,
            width: 980,
            height: 720,
        };
        assert_eq!(placement(overhanging, main_display(), 1.0), None);
    }

    #[test]
    fn a_window_on_another_display_is_centred() {
        // The person works on the second display; the window is still on the
        // first, which is the reported "opening does nothing".
        let window = Rect {
            x: 200,
            y: 100,
            width: 980,
            height: 720,
        };
        let second = Rect {
            x: 1440,
            y: 0,
            width: 1440,
            height: 875,
        };
        assert_eq!(
            placement(window, second, 1.0),
            Some(Place {
                x: 1440 + 230,
                y: 77,
                width: 980,
                height: 720,
            })
        );
    }

    #[test]
    fn a_smaller_display_gets_a_smaller_window_that_fits() {
        // 1366×768 beside the main display, as in the report.
        let window = Rect {
            x: 200,
            y: 100,
            width: 980,
            height: 720,
        };
        let small = Rect {
            x: 1470,
            y: 0,
            width: 1366,
            height: 743,
        };
        let place = placement(window, small, 1.0).expect("another display");
        assert_eq!((place.x, place.y), (1470 + 193, 11));
        assert_eq!((place.width, place.height), (980, 720));
        // Nothing of it hangs off that display.
        assert!(place.x >= small.x && place.x + place.width as i32 <= small.x + small.width as i32);
        assert!(
            place.y >= small.y && place.y + place.height as i32 <= small.y + small.height as i32
        );
    }

    #[test]
    fn a_display_too_short_shrinks_the_window_and_stops_at_the_minimum() {
        let window = Rect {
            x: 0,
            y: 0,
            width: 980,
            height: 720,
        };
        // Shorter than 720 but taller than the minimum.
        let short = Rect {
            x: 1440,
            y: 0,
            width: 1366,
            height: 700,
        };
        let place = placement(window, short, 1.0).expect("another display");
        assert_eq!(place.height, 700);
        // Narrower than the minimum: the minimum wins, and the window is held
        // at the display's edge rather than pushed off screen.
        let tiny = Rect {
            x: 1440,
            y: 0,
            width: 600,
            height: 500,
        };
        let place = placement(window, tiny, 1.0).expect("another display");
        assert_eq!(
            (place.width, place.height),
            (MIN_WIDTH as u32, MIN_HEIGHT as u32)
        );
        assert_eq!((place.x, place.y), (1440, 0));
    }

    /// Each display owns its scale factor: the size is computed in the target's
    /// pixels, not the display the window came from.
    #[test]
    fn the_target_display_scale_decides_the_pixel_size() {
        let window = Rect {
            x: 0,
            y: 0,
            width: 1960,
            height: 1440,
        };
        let retina = Rect {
            x: 2880,
            y: 0,
            width: 2880,
            height: 1770,
        };
        let place = placement(window, retina, 2.0).expect("another display");
        assert_eq!((place.width, place.height), (1960, 1440));
        assert_eq!((place.x, place.y), (2880 + 460, (1770 - 1440) / 2));
        // A 2× display shorter than the design height: still ≥ the 2× minimum.
        let short = Rect {
            x: 2880,
            y: 0,
            width: 2560,
            height: 1400,
        };
        let place = placement(window, short, 2.0).expect("another display");
        assert_eq!(place.height, 1400);
        assert!(place.height >= (MIN_HEIGHT * 2.0) as u32);
    }
}
