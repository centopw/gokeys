//! Where the window opens: on the display the person is looking at.
//!
//! A second display is a second coordinate space, and a window centred on the
//! *primary* one opens where nobody is looking — which reads as "opening does
//! nothing". The menu-bar item that opens it is under the mouse pointer, so the
//! display with the pointer is the display to use.
//!
//! The permission banner is the second part: it belongs beside the System
//! Settings window, not at the bottom of the display, so [`banner`] puts it
//! there from that window's own rectangle.
//!
//! This module is the arithmetic only: no window, no AppKit, so it can be
//! proven on any machine.

/// The window's design size, in points (`tauri.conf.json`).
pub const WIDTH: f64 = 980.0;
pub const HEIGHT: f64 = 720.0;
/// The smallest the window may get, in points (`minWidth`/`minHeight`).
pub const MIN_WIDTH: f64 = 760.0;
pub const MIN_HEIGHT: f64 = 560.0;

/// The banner's size in points: one row, the 62 pt icon and its border.
pub const BANNER_WIDTH: f64 = 520.0;
pub const BANNER_HEIGHT: f64 = 96.0;
/// The space between the Settings window's lower edge and the banner.
pub const GAP: f64 = 12.0;
/// How far the banner keeps from the bottom of the display when there is no
/// Settings window to sit under.
pub const MARGIN: f64 = 24.0;
/// How much of a System Settings window is its sidebar: the banner is centred
/// on the content column beside it, not on the whole window.
pub const SIDEBAR: f64 = 215.0;

/// A rectangle in a display's coordinate space: physical pixels for
/// [`placement`], Cocoa screen points for [`banner`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Whether `point` is on this rectangle.
    pub fn holds(&self, x: i32, y: i32) -> bool {
        x >= self.x
            && x < self.x + self.width as i32
            && y >= self.y
            && y < self.y + self.height as i32
    }

    pub fn centre(&self) -> (i32, i32) {
        (
            self.x + self.width as i32 / 2,
            self.y + self.height as i32 / 2,
        )
    }
}

/// The window of an application that the banner belongs under: its largest
/// layer-0 window.
///
/// Not the first one listed. A sheet is layer 0 too, and the list arrives front
/// to back, so a sheet comes before the window it hangs on. The banner belongs
/// under the window that holds the list the person is being sent to, not under
/// the small sheet in front of it; a parent is larger than anything it shows.
pub fn panel<I: IntoIterator<Item = (i64, Rect)>>(windows: I) -> Option<Rect> {
    windows
        .into_iter()
        .filter(|(layer, _)| *layer == 0)
        .map(|(_, rect)| rect)
        .fold(None, |best: Option<Rect>, rect| match best {
            // A tie keeps the earlier window: the first of two equal windows is
            // the one in front.
            Some(best) if area(&best) >= area(&rect) => Some(best),
            _ => Some(rect),
        })
}

/// A rectangle's area, in points²: only ever used to compare windows.
fn area(rect: &Rect) -> u64 {
    u64::from(rect.width) * u64::from(rect.height)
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

/// Where the banner goes, in Cocoa screen points.
///
/// `work` is the work area of the display the Settings window is on. `settings`
/// is that window's rectangle, read from the window list (owner pid, layer and
/// bounds need no grant; only its title does, and that is not read). The
/// banner sits under the window's lower edge, centred on the content column
/// beside its sidebar — the column the pane the person is being sent to lives
/// in. When the display has no room left below the window it overlaps the
/// window's lower edge instead, and either way it stays inside the work area.
///
/// With no Settings window (never opened, minimised, closed) there is nothing
/// to sit under: the banner goes to the bottom of that display, where it was
/// before it learned to follow.
pub fn banner(work: Rect, settings: Option<Rect>) -> Place {
    let width = BANNER_WIDTH.round() as u32;
    let height = BANNER_HEIGHT.round() as u32;
    let right = work.x + work.width as i32;
    let floor = work.y + work.height as i32;
    // A window or display too small for the banner keeps it on the left and
    // top edge rather than pushing it off screen.
    let leftmost = work.x;
    let rightmost = (right - width as i32).max(leftmost);
    let Some(window) = settings else {
        return Place {
            x: leftmost + ((work.width as i32 - width as i32) / 2).max(0),
            y: work.y + (work.height as i32 - height as i32 - MARGIN as i32).max(0),
            width,
            height,
        };
    };
    // The content column: what is right of the sidebar, which a window narrower
    // than the sidebar does not have.
    let sidebar = (SIDEBAR as i32).min(window.width as i32).max(0);
    let column_x = window.x + sidebar;
    let column_width = window.width as i32 - sidebar;
    let centre = column_x + column_width / 2;
    let x = (centre - width as i32 / 2).clamp(leftmost, rightmost);
    // Under the window when that fits; otherwise over its lower edge, which is
    // where a window reaching the bottom of the display leaves the banner.
    let below = window.y + window.height as i32 + GAP as i32;
    let y = below.min(floor - height as i32 - MARGIN as i32).max(work.y);
    Place {
        x,
        y,
        width,
        height,
    }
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

    /// A sheet is layer 0 and comes before its parent, so the window picked is
    /// the parent: the one the person is being sent to work in.
    #[test]
    fn the_window_picked_is_the_parent_not_the_sheet_in_front_of_it() {
        let sheet = Rect {
            x: 500,
            y: 200,
            width: 300,
            height: 120,
        };
        let parent = Rect {
            x: 400,
            y: 80,
            width: 800,
            height: 632,
        };
        // Front to back: the sheet first.
        assert_eq!(panel([(0, sheet), (0, parent)]), Some(parent));
        // A layer that is not 0 is never the window: menus, panels and the
        // menu bar are on other layers.
        assert_eq!(panel([(25, sheet), (3, parent)]), None);
        assert_eq!(panel([]), None);
        // Equal windows keep the one in front.
        assert_eq!(panel([(0, sheet), (0, sheet)]), Some(sheet));
    }

    /// The banner under the Settings window, centred on its content column:
    /// 215 of the window's 800 points are sidebar, so the column runs from
    /// x=515 to x=1100, whose middle is 807; a 520 pt banner is centred there.
    #[test]
    fn the_banner_sits_under_the_window_on_its_content_column() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1512,
            height: 982,
        };
        let settings = Rect {
            x: 300,
            y: 200,
            width: 800,
            height: 600,
        };
        assert_eq!(
            banner(work, Some(settings)),
            Place {
                x: 807 - 260,
                y: 200 + 600 + GAP as i32,
                width: 520,
                height: 96,
            }
        );
    }

    /// A window that reaches the bottom of the display leaves no room under it:
    /// the banner overlaps its lower edge and stays on the display.
    #[test]
    fn the_banner_overlaps_the_edge_when_there_is_no_room_below() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1512,
            height: 982,
        };
        let tall = Rect {
            x: 300,
            y: 300,
            width: 800,
            height: 682,
        };
        let place = banner(work, Some(tall));
        assert_eq!(
            place.y + place.height as i32,
            work.height as i32 - MARGIN as i32
        );
        // Over the window's own lower edge, not under it, and on the display.
        assert!(place.y < tall.y + tall.height as i32);
        assert!(place.y >= work.y);
    }

    /// Near the left and right edges a centred banner would hang off the
    /// display; it is held on it instead.
    #[test]
    fn the_banner_is_kept_on_the_display() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1512,
            height: 982,
        };
        // A window at the left edge: its content column's centre is less than
        // half a banner from that edge.
        let left = Rect {
            x: 0,
            y: 100,
            width: 300,
            height: 300,
        };
        assert_eq!(banner(work, Some(left)).x, 0);
        let right = Rect {
            x: 1200,
            y: 100,
            width: 400,
            height: 300,
        };
        assert_eq!(banner(work, Some(right)).x, 1512 - 520);
        // A display narrower than the banner keeps it at the left edge, and a
        // window narrower than the sidebar has no content column to centre on.
        let narrow = Rect {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
        };
        assert_eq!(banner(narrow, Some(left)).x, 0);
        let sheet = Rect {
            x: 40,
            y: 40,
            width: 120,
            height: 80,
        };
        assert_eq!(banner(work, Some(sheet)).x, 0);
    }

    /// Each display is its own coordinate space, negative origins included: a
    /// display to the left of the main one is never mistaken for the origin.
    #[test]
    fn a_display_left_of_the_main_one_places_the_banner_on_itself() {
        let work = Rect {
            x: -1512,
            y: 0,
            width: 1512,
            height: 982,
        };
        let settings = Rect {
            x: -1200,
            y: 100,
            width: 800,
            height: 600,
        };
        let place = banner(work, Some(settings));
        assert_eq!(place.x, -693 - 260);
        assert_eq!(place.y, 100 + 600 + GAP as i32);
        assert!(place.x >= work.x && place.x + place.width as i32 <= work.x + work.width as i32);
        // The same fallback spot on a display whose origin is negative.
        let spot = banner(work, None);
        assert_eq!(spot.x, -1512 + (1512 - 520) / 2);
        assert_eq!(spot.y, 982 - 96 - MARGIN as i32);
    }

    /// No Settings window: the bottom of the display, as before the banner
    /// learned to follow it.
    #[test]
    fn without_a_settings_window_the_banner_keeps_the_bottom_spot() {
        let work = Rect {
            x: 100,
            y: 50,
            width: 800,
            height: 600,
        };
        assert_eq!(
            banner(work, None),
            Place {
                x: 100 + (800 - 520) / 2,
                y: 50 + 600 - 96 - MARGIN as i32,
                width: 520,
                height: 96,
            }
        );
    }
}
