//! The status-bar icon, drawn from the design's vectors.
//!
//! The menu-bar item must state the language at a glance even when its title is
//! empty, so the image is drawn here instead of taken from an asset: two
//! shapes, the `V` plate from `menubar-v.svg` and the `E` ring from
//! `menubar-e.svg`, at the design's 18 pt height.
//!
//! The drawing is CoreGraphics, not AppKit, because the tests need pixels:
//! the same path list is filled into a bitmap, which becomes the `NSImage` the
//! status button shows. Anti-aliased edges are expected; the tests compare the
//! interior of each shape and the bounding pixels of the two languages.
//!
//! Colours are the design's, and `Biểu tượng xám` means a *template* image:
//! black with alpha, which macOS draws in the menu bar's own colour. Without
//! it the Vietnamese plate is `#1a46d2` (`#a9c0ff` on a dark menu bar) and the
//! English ring is `#5b6785` (`#97a5cf` on dark).
//!
//! Paused capture draws the same picture at 45 %. A transport that cannot type
//! keeps the full colour and puts a plain 6 pt amber dot on the tile's
//! top-right corner, with a 1 pt clearance cut around it; the tile and letter
//! shrink to 80 % so the letter stays whole and centred. The accessibility
//! label says which state it is; the title is only the fallback when no image
//! can be drawn.

use std::ffi::CString;

use gokeys_core::Language;

use crate::ffi;
use crate::menu::Capture;

/// The icon's height in points, from the design (`menubar-v.svg`, 100 units).
const POINTS: f64 = 18.0;
/// Design units per point.
const UNIT: f64 = POINTS / 100.0;
/// Raster scale: 2x, so the icon is sharp on every display and macOS can scale
/// it down for a 1x menu bar.
const SCALE: f64 = 2.0;

/// `#1a46d2`: the Vietnamese plate on a light menu bar.
const BLUE_LIGHT: (f64, f64, f64) = (
    0x1a as f64 / 255.0,
    0x46 as f64 / 255.0,
    0xd2 as f64 / 255.0,
);
/// `#a9c0ff`: the same plate on a dark menu bar.
const BLUE_DARK: (f64, f64, f64) = (
    0xa9 as f64 / 255.0,
    0xc0 as f64 / 255.0,
    0xff as f64 / 255.0,
);
/// `#5b6785`: the English ring on a light menu bar.
const SLATE_LIGHT: (f64, f64, f64) = (
    0x5b as f64 / 255.0,
    0x67 as f64 / 255.0,
    0x85 as f64 / 255.0,
);
/// `#97a5cf`: the English ring on a dark menu bar.
const SLATE_DARK: (f64, f64, f64) = (
    0x97 as f64 / 255.0,
    0xa5 as f64 / 255.0,
    0xcf as f64 / 255.0,
);
/// A paused icon keeps the same picture at 45% strength.
const PAUSED_ALPHA: f64 = 0.45;
/// The cannot-type dot: 6 pt across, on the tile's top-right corner, with a
/// 1 pt clear gap cut around it.
const DOT_RADIUS: f64 = 3.0;
const DOT_GAP: f64 = 4.0;
/// Where the dot sits, clamped so the whole dot stays inside the 18 pt image.
const DOT_CENTER: (f64, f64) = (15.0, 3.2);
/// The tile and letter shrink to make room for the dot in that state; the
/// letter stays whole and centred in its tile.
const CANNOT_TYPE_SCALE: f64 = 0.8;
/// `#d97706` on a light menu bar, `#fbbf24` on a dark one.
const AMBER_LIGHT: (f64, f64, f64) = (
    0xd9 as f64 / 255.0,
    0x77 as f64 / 255.0,
    0x06 as f64 / 255.0,
);
const AMBER_DARK: (f64, f64, f64) = (
    0xfb as f64 / 255.0,
    0xbf as f64 / 255.0,
    0x24 as f64 / 255.0,
);

/// Everything the drawing depends on; equality drives the redraw cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Icon {
    /// Which glyph.
    pub language: Language,
    /// `Biểu tượng xám`: a template image macOS colours itself.
    pub template: bool,
    /// The menu bar behind the icon is dark.
    pub dark: bool,
    /// Working, paused, or unable to type.
    pub capture: Capture,
}

impl Icon {
    /// The accessibility label: the language, plus what the state means.
    pub fn label(self) -> &'static str {
        match (self.language, self.capture) {
            (Language::Vietnamese, Capture::Working) => "Tiếng Việt",
            (Language::English, Capture::Working) => "Tiếng Anh",
            (Language::Vietnamese, Capture::Paused) => "Tiếng Việt, đang tạm nghỉ",
            (Language::English, Capture::Paused) => "Tiếng Anh, đang tạm nghỉ",
            (Language::Vietnamese, Capture::CannotType) => "Tiếng Việt, chưa gõ được",
            (Language::English, Capture::CannotType) => "Tiếng Anh, chưa gõ được",
        }
    }

    /// The strength every stroke and fill is drawn at.
    fn alpha(self) -> f64 {
        if self.capture == Capture::Paused {
            PAUSED_ALPHA
        } else {
            1.0
        }
    }

    /// The fill or stroke colour, in sRGB components.
    fn tint(self) -> (f64, f64, f64) {
        if self.template {
            return (0.0, 0.0, 0.0);
        }
        match self.language {
            Language::Vietnamese if self.dark => BLUE_DARK,
            Language::Vietnamese => BLUE_LIGHT,
            Language::English if self.dark => SLATE_DARK,
            Language::English => SLATE_LIGHT,
        }
    }
}

/// Draw `icon` into a fresh bitmap and wrap it in an `NSImage` of 18 pt, with
/// the language as its accessibility description and the template flag from
/// `Biểu tượng xám`.
///
/// # Safety
///
/// AppKit must be usable in this process (it is, in the daemon and in tests).
/// The image is autoreleased: whoever keeps it (the status button does) takes
/// its own reference before the pool drains.
pub(crate) unsafe fn image(icon: Icon) -> ffi::ObjcObject {
    unsafe {
        let cg_image = render(icon, SCALE);
        if cg_image.is_null() {
            return std::ptr::null_mut();
        }
        let object = nsimage(cg_image);
        ffi::CGImageRelease(cg_image);
        if object.is_null() {
            return object;
        }
        send1_bool(
            object,
            ffi::lookup_selector(c"setTemplate:".as_ptr()),
            icon.template,
        );
        let label = CString::new(icon.label()).unwrap_or_default();
        send1_id(
            object,
            ffi::lookup_selector(c"setAccessibilityDescription:".as_ptr()),
            nsstring(label.as_c_str()),
        );
        // `alloc`/`init` returns +1 and the button retains what it is given:
        // hand the reference to the caller's autorelease pool, or one image
        // (and its 2x bitmap) would leak on every one-second redraw.
        send0_void(object, ffi::lookup_selector(c"autorelease".as_ptr()));
        object
    }
}

/// Draw `icon` at `scale` and return the bitmap as a `CGImage`.
unsafe fn render(icon: Icon, scale: f64) -> ffi::CGImageRef {
    unsafe {
        let context = new_context(scale);
        if context.is_null() {
            return std::ptr::null_mut();
        }
        draw(icon, context);
        let image = ffi::CGBitmapContextCreateImage(context);
        ffi::CGContextRelease(context);
        image
    }
}

/// An RGBA bitmap context in sRGB, with the origin moved to the top left so
/// the design's coordinates (y grows down, like the SVG) can be used directly.
unsafe fn new_context(scale: f64) -> ffi::CGContextRef {
    unsafe {
        let space = ffi::CGColorSpaceCreateWithName(ffi::kCGColorSpaceSRGB);
        if space.is_null() {
            return std::ptr::null_mut();
        }
        let side = (POINTS * scale) as usize;
        let context = ffi::CGBitmapContextCreate(
            std::ptr::null_mut(),
            side,
            side,
            8,
            0,
            space,
            ffi::K_CG_IMAGE_ALPHA_PREMULTIPLIED_LAST | ffi::K_CG_BITMAP_BYTE_ORDER_32_BIG,
        );
        ffi::CGColorSpaceRelease(space);
        if context.is_null() {
            return context;
        }
        // Device units are pixels, so the flip's translation is in pixels too.
        ffi::CGContextTranslateCTM(context, 0.0, POINTS * scale);
        ffi::CGContextScaleCTM(context, scale, -scale);
        context
    }
}

/// The whole picture: one plate and one glyph.
///
/// Coordinates are the SVGs' own 100-unit box times [`UNIT`].
unsafe fn draw(icon: Icon, context: ffi::CGContextRef) {
    unsafe {
        let (r, g, b) = icon.tint();
        let alpha = icon.alpha();
        ffi::CGContextSetRGBFillColor(context, r, g, b, alpha);
        ffi::CGContextSetRGBStrokeColor(context, r, g, b, alpha);
        ffi::CGContextSetLineCap(context, ffi::K_CG_LINE_CAP_ROUND);
        ffi::CGContextSetLineJoin(context, ffi::K_CG_LINE_JOIN_ROUND);

        // The dot's clearance needs the corner; the letter shrinks with the
        // tile so it stays whole and centred instead of being clipped.
        let scale = if icon.capture == Capture::CannotType {
            CANNOT_TYPE_SCALE
        } else {
            1.0
        };
        ffi::CGContextSaveGState(context);
        ffi::CGContextTranslateCTM(context, POINTS / 2.0, POINTS / 2.0);
        ffi::CGContextScaleCTM(context, scale, scale);
        ffi::CGContextTranslateCTM(context, -POINTS / 2.0, -POINTS / 2.0);

        match icon.language {
            Language::Vietnamese => {
                // `menubar-v.svg`: the filled plate, then the V knocked out.
                let plate = rounded_rect(8.0, 10.0, 84.0, 80.0, 30.0);
                ffi::CGContextAddPath(context, plate);
                ffi::CGContextFillPath(context);
                ffi::CGPathRelease(plate);

                clear(context);
                line(context, &[(33.0, 33.0), (50.0, 68.0), (67.0, 33.0)], 11.0);
                normal(context);
            }
            Language::English => {
                // `menubar-e.svg`: a stroked ring and the E, both round-joined.
                let ring = rounded_rect(13.0, 15.0, 74.0, 70.0, 23.0);
                ffi::CGContextSetLineWidth(context, 9.0 * UNIT);
                ffi::CGContextAddPath(context, ring);
                ffi::CGContextStrokePath(context);
                ffi::CGPathRelease(ring);
                line(
                    context,
                    &[(63.0, 32.0), (38.0, 32.0), (38.0, 68.0), (63.0, 68.0)],
                    11.0,
                );
                line(context, &[(38.0, 50.0), (59.0, 50.0)], 11.0);
            }
        }

        ffi::CGContextRestoreGState(context);

        if icon.capture == Capture::CannotType {
            cannot_type_dot(context, icon);
        }
    }
}

/// The plain dot for a transport that cannot type.
///
/// A 3 pt radius (6 pt across) sits on the tile's top-right corner; a 4 pt
/// radius hole is cut from the tile first, so a full 1 pt of background
/// separates the dot from the tile or ring. Amber on a coloured menu bar,
/// black in a template image (macOS colours that one itself).
unsafe fn cannot_type_dot(context: ffi::CGContextRef, icon: Icon) {
    unsafe {
        // Cut the clearance out of whatever is underneath: the plate or the
        // ring, never the letter (the tile is scaled to keep it whole).
        clear(context);
        circle(context, DOT_CENTER, DOT_GAP);
        normal(context);

        let (r, g, b) = if icon.template {
            (0.0, 0.0, 0.0)
        } else if icon.dark {
            AMBER_DARK
        } else {
            AMBER_LIGHT
        };
        ffi::CGContextSetRGBFillColor(context, r, g, b, 1.0);
        circle(context, DOT_CENTER, DOT_RADIUS);
    }
}

/// Fill a circle in point coordinates.
unsafe fn circle(context: ffi::CGContextRef, center: (f64, f64), radius: f64) {
    let rect = ffi::CGRect {
        origin: ffi::CGPoint {
            x: center.0 - radius,
            y: center.1 - radius,
        },
        size: ffi::CGSize {
            width: radius * 2.0,
            height: radius * 2.0,
        },
    };
    let path = ffi::CGPathCreateWithEllipseInRect(rect, std::ptr::null());
    ffi::CGContextAddPath(context, path);
    ffi::CGContextFillPath(context);
    ffi::CGPathRelease(path);
}

/// A rounded rectangle in design units, as a path in point coordinates.
unsafe fn rounded_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> ffi::CGPathRef {
    let rect = ffi::CGRect {
        origin: ffi::CGPoint {
            x: x * UNIT,
            y: y * UNIT,
        },
        size: ffi::CGSize {
            width: width * UNIT,
            height: height * UNIT,
        },
    };
    ffi::CGPathCreateWithRoundedRect(rect, radius * UNIT, radius * UNIT, std::ptr::null())
}

/// Stroke a polyline in design units.
unsafe fn line(context: ffi::CGContextRef, points: &[(f64, f64)], width: f64) {
    unsafe {
        ffi::CGContextSetLineWidth(context, width * UNIT);
        let Some((first, rest)) = points.split_first() else {
            return;
        };
        ffi::CGContextMoveToPoint(context, first.0 * UNIT, first.1 * UNIT);
        for point in rest {
            ffi::CGContextAddLineToPoint(context, point.0 * UNIT, point.1 * UNIT);
        }
        ffi::CGContextStrokePath(context);
    }
}

unsafe fn clear(context: ffi::CGContextRef) {
    ffi::CGContextSetBlendMode(context, ffi::K_CG_BLEND_MODE_CLEAR);
}

unsafe fn normal(context: ffi::CGContextRef) {
    ffi::CGContextSetBlendMode(context, ffi::K_CG_BLEND_MODE_NORMAL);
}

/// `[[NSImage alloc] initWithCGImage:size:]` at the design's point size.
unsafe fn nsimage(cg_image: ffi::CGImageRef) -> ffi::ObjcObject {
    unsafe {
        let class = ffi::lookup_class(c"NSImage".as_ptr());
        if class.is_null() {
            return std::ptr::null_mut();
        }
        let allocated = send0(class, ffi::lookup_selector(c"alloc".as_ptr()));
        let send: extern "C" fn(
            ffi::ObjcObject,
            ffi::ObjcSel,
            ffi::CGImageRef,
            ffi::CGSize,
        ) -> ffi::ObjcObject = std::mem::transmute(ffi::objc_msgSend as *const ());
        send(
            allocated,
            ffi::lookup_selector(c"initWithCGImage:size:".as_ptr()),
            cg_image,
            ffi::CGSize {
                width: POINTS,
                height: POINTS,
            },
        )
    }
}

/// `+[NSString stringWithUTF8String:]`; autoreleased.
unsafe fn nsstring(text: &std::ffi::CStr) -> ffi::ObjcObject {
    let class = ffi::lookup_class(c"NSString".as_ptr());
    if class.is_null() {
        return std::ptr::null_mut();
    }
    ffi::msg_send_id_cstr(
        class,
        ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
        text.as_ptr(),
    )
}

unsafe fn send0(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send1_id(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: ffi::ObjcObject) {
    if value.is_null() {
        return;
    }
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send0_void(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector);
}

unsafe fn send1_bool(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: bool) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, bool) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One drawn icon, copied out of its bitmap: RGBA, row-major, top row first.
    struct Raster {
        width: usize,
        height: usize,
        /// The context's own stride: CoreGraphics pads rows for alignment, so
        /// indexing by width would shear the picture diagonally.
        stride: usize,
        pixels: Vec<u8>,
    }

    impl Raster {
        /// One pixel of the design's 18 pt square, y growing down.
        ///
        /// A bitmap context's first row is the picture's top row, which is the
        /// same direction the design's coordinates use.
        fn at_point(&self, x: f64, y: f64) -> (u8, u8, u8, u8) {
            self.at((x * SCALE) as usize, (y * SCALE) as usize)
        }

        fn at(&self, x: usize, y: usize) -> (u8, u8, u8, u8) {
            let i = y * self.stride + x * 4;
            (
                self.pixels[i],
                self.pixels[i + 1],
                self.pixels[i + 2],
                self.pixels[i + 3],
            )
        }

        /// Opaque pixels whose colour is within `slack` of `rgba`.
        fn count_near(&self, rgba: (u8, u8, u8, u8), slack: u8) -> usize {
            (0..self.height)
                .flat_map(|y| (0..self.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let p = self.at(x, y);
                    p.3.abs_diff(rgba.3) <= slack
                        && p.0.abs_diff(rgba.0) <= slack
                        && p.1.abs_diff(rgba.1) <= slack
                        && p.2.abs_diff(rgba.2) <= slack
                })
                .count()
        }

        fn opaque(&self) -> usize {
            self.pixels.chunks_exact(4).filter(|p| p[3] > 0).count()
        }

        fn differing(&self, other: &Raster) -> usize {
            assert_eq!((self.width, self.height), (other.width, other.height));
            let mut count = 0;
            for y in 0..self.height {
                for x in 0..self.width {
                    if self.at(x, y) != other.at(x, y) {
                        count += 1;
                    }
                }
            }
            count
        }
    }

    fn raster(icon: Icon) -> Raster {
        raster_at(icon, SCALE)
    }

    fn raster_at(icon: Icon, scale: f64) -> Raster {
        unsafe {
            let context = new_context(scale);
            assert!(!context.is_null(), "bitmap context");
            draw(icon, context);
            let side = (POINTS * scale) as usize;
            let stride = ffi::CGBitmapContextGetBytesPerRow(context);
            let data = ffi::CGBitmapContextGetData(context);
            assert!(!data.is_null(), "bitmap data");
            let pixels = std::slice::from_raw_parts(data.cast::<u8>(), stride * side).to_vec();
            ffi::CGContextRelease(context);
            Raster {
                width: side,
                height: side,
                stride,
                pixels,
            }
        }
    }

    fn icon(language: Language) -> Icon {
        Icon {
            language,
            template: false,
            dark: false,
            capture: Capture::Working,
        }
    }

    #[test]
    fn vietnamese_is_the_designs_blue_on_a_light_menu_bar() {
        let drawn = raster(icon(Language::Vietnamese));
        assert!(
            drawn.count_near((0x1a, 0x46, 0xd2, 255), 2) > 100,
            "the plate is #1a46d2"
        );
    }

    #[test]
    fn vietnamese_uses_the_pale_blue_on_a_dark_menu_bar() {
        let drawn = raster(Icon {
            dark: true,
            ..icon(Language::Vietnamese)
        });
        assert!(
            drawn.count_near((0xa9, 0xc0, 0xff, 255), 2) > 100,
            "the dark plate is #a9c0ff"
        );
        assert_eq!(
            drawn.count_near((0x1a, 0x46, 0xd2, 255), 2),
            0,
            "the light blue is not used on a dark bar"
        );
    }

    #[test]
    fn english_is_slate_on_a_light_menu_bar() {
        let drawn = raster(icon(Language::English));
        assert!(
            drawn.count_near((0x5b, 0x67, 0x85, 255), 2) > 60,
            "the ring is #5b6785"
        );
        assert_eq!(drawn.count_near((0x1a, 0x46, 0xd2, 255), 2), 0);
    }

    #[test]
    fn english_is_lighter_slate_on_a_dark_menu_bar() {
        let drawn = raster(Icon {
            dark: true,
            ..icon(Language::English)
        });
        assert!(
            drawn.count_near((0x97, 0xa5, 0xcf, 255), 2) > 60,
            "the ring is #97a5cf"
        );
        assert_eq!(drawn.count_near((0x5b, 0x67, 0x85, 255), 2), 0);
    }

    #[test]
    fn the_two_languages_draw_different_pixels() {
        let v = raster(icon(Language::Vietnamese));
        let e = raster(icon(Language::English));
        // The V's plate is filled and the E's ring is not, and the V's middle
        // is a hole while the E's middle bar is ink: the pictures differ by
        // hundreds of pixels, not by an anti-aliased edge or two.
        assert!(v.differing(&e) > 80, "V and E are different pictures");
        // The V's plate is solid between its top edge and the letter, while the
        // E shows its grey middle bar at the same height.
        assert_eq!(v.at_point(9.0, 4.5), (0x1a, 0x46, 0xd2, 255));
        assert_eq!(e.at_point(9.0, 9.0), (0x5b, 0x67, 0x85, 255));
    }

    #[test]
    fn a_template_icon_is_black_with_alpha() {
        for language in [Language::Vietnamese, Language::English] {
            let drawn = raster(Icon {
                template: true,
                ..icon(language)
            });
            for y in 0..drawn.height {
                for x in 0..drawn.width {
                    let (r, g, b, a) = drawn.at(x, y);
                    assert!(
                        r == g && g == b,
                        "template pixel at {x},{y} is coloured: {r},{g},{b},{a}"
                    );
                }
            }
            assert!(drawn.opaque() > 100, "the icon is visible");
        }
    }

    #[test]
    fn gray_icon_sets_the_template_flag_and_off_clears_it() {
        unsafe {
            for template in [true, false] {
                let image = image(Icon {
                    template,
                    ..icon(Language::Vietnamese)
                });
                assert!(!image.is_null());
                let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> bool =
                    std::mem::transmute(ffi::objc_msgSend as *const ());
                assert_eq!(
                    send(image, ffi::lookup_selector(c"isTemplate".as_ptr())),
                    template,
                    "the NSImage template flag follows Biểu tượng xám"
                );
            }
        }
    }

    #[test]
    fn every_language_and_template_has_a_picture() {
        for language in [Language::Vietnamese, Language::English] {
            for template in [false, true] {
                for dark in [false, true] {
                    let drawn = raster(Icon {
                        language,
                        template,
                        dark,
                        capture: Capture::Working,
                    });
                    assert!(drawn.opaque() > 40, "{language:?} {template} {dark}");
                }
            }
        }
    }

    #[test]
    fn paused_is_the_same_picture_at_forty_five_percent() {
        for language in [Language::Vietnamese, Language::English] {
            let normal = raster(icon(language));
            let paused = raster(Icon {
                capture: Capture::Paused,
                ..icon(language)
            });
            // Interior of the V's plate / of the E's middle bar: same colour,
            // 45% strength (premultiplied, so the bytes shrink too).
            let point = match language {
                Language::Vietnamese => (9.0, 4.5),
                Language::English => (9.0, 9.0),
            };
            let (_, _, _, full) = normal.at_point(point.0, point.1);
            let (_, _, _, dimmed) = paused.at_point(point.0, point.1);
            assert_eq!(full, 255);
            assert!(
                (113..=117).contains(&dimmed),
                "{language:?}: {dimmed} is 45% of 255"
            );
        }
    }

    #[test]
    fn paused_stays_legible_on_a_template_icon() {
        let paused = raster(Icon {
            template: true,
            capture: Capture::Paused,
            ..icon(Language::Vietnamese)
        });
        let (_, _, _, alpha) = paused.at_point(9.0, 4.5);
        assert!((113..=117).contains(&alpha), "template paused: {alpha}");
    }

    #[test]
    fn cannot_type_is_a_plain_amber_dot_on_the_corner() {
        for (language, gap_point, plate_point) in [
            // A point inside the 1 pt clearance, and the plate just outside it.
            (Language::Vietnamese, (11.75, 4.5), (10.82, 4.87)),
            (Language::English, (11.5, 3.96), (10.0, 4.0)),
        ] {
            let normal = raster(icon(language));
            let broken = raster(Icon {
                capture: Capture::CannotType,
                ..icon(language)
            });
            let dot = broken.at_point(DOT_CENTER.0, DOT_CENTER.1);
            assert_eq!(
                (dot.0, dot.1, dot.2, dot.3),
                (0xd9, 0x77, 0x06, 255),
                "{language:?}: the dot is #d97706"
            );
            assert_eq!(
                broken.at_point(gap_point.0, gap_point.1).3,
                0,
                "{language:?}: the clearance is cut out"
            );
            assert_eq!(
                broken.at_point(plate_point.0, plate_point.1).3,
                255,
                "{language:?}: the tile survives outside the clearance"
            );
            // The dot exists only in this state.
            assert_ne!(
                normal.at_point(DOT_CENTER.0, DOT_CENTER.1),
                broken.at_point(DOT_CENTER.0, DOT_CENTER.1),
                "{language:?}: working has no dot"
            );
        }
    }

    #[test]
    fn the_cannot_type_dot_follows_the_menu_bar_without_haloes() {
        let dark = raster(Icon {
            dark: true,
            capture: Capture::CannotType,
            ..icon(Language::Vietnamese)
        });
        assert_eq!(
            dark.at_point(DOT_CENTER.0, DOT_CENTER.1),
            (0xfb, 0xbf, 0x24, 255),
            "the dark dot is #fbbf24"
        );

        let template = raster(Icon {
            template: true,
            capture: Capture::CannotType,
            ..icon(Language::English)
        });
        assert_eq!(
            template.at_point(DOT_CENTER.0, DOT_CENTER.1),
            (0, 0, 0, 255),
            "a template dot is black with alpha"
        );
    }

    #[test]
    fn every_capture_state_changes_the_pixels() {
        for language in [Language::Vietnamese, Language::English] {
            let working = raster(icon(language));
            let paused = raster(Icon {
                capture: Capture::Paused,
                ..icon(language)
            });
            let broken = raster(Icon {
                capture: Capture::CannotType,
                ..icon(language)
            });
            assert!(working.differing(&paused) > 80, "{language:?} paused");
            assert!(working.differing(&broken) > 5, "{language:?} cannot type");
        }
    }

    #[test]
    fn the_label_states_the_capture_state() {
        for (capture, vietnamese, english) in [
            (Capture::Working, "Tiếng Việt", "Tiếng Anh"),
            (
                Capture::Paused,
                "Tiếng Việt, đang tạm nghỉ",
                "Tiếng Anh, đang tạm nghỉ",
            ),
            (
                Capture::CannotType,
                "Tiếng Việt, chưa gõ được",
                "Tiếng Anh, chưa gõ được",
            ),
        ] {
            assert_eq!(
                Icon {
                    capture,
                    ..icon(Language::Vietnamese)
                }
                .label(),
                vietnamese
            );
            assert_eq!(
                Icon {
                    capture,
                    ..icon(Language::English)
                }
                .label(),
                english
            );
        }
    }

    /// Write the pictures a person reviews: both languages, light and dark, at
    /// 1x and 2x, plus one template sample.
    ///
    /// Ignored by default: a test run must not leave files behind. Run it with
    /// `cargo test -p gokeys-macos --lib -- --ignored gokeys_icon_pictures`.
    #[test]
    #[ignore = "writes /tmp/gokeys-icon-*.png for review"]
    fn gokeys_icon_pictures() {
        unsafe {
            for (language, name) in [(Language::Vietnamese, "v"), (Language::English, "e")] {
                for (dark, tone) in [(false, "light"), (true, "dark")] {
                    for (scale, size) in [(1.0, "1x"), (2.0, "2x")] {
                        let icon = Icon {
                            language,
                            dark,
                            ..icon(language)
                        };
                        let path = format!("/tmp/gokeys-icon-{name}-{tone}-{size}.png");
                        write_png(icon, scale, &path);
                    }
                }
            }
            for (language, name) in [(Language::Vietnamese, "v"), (Language::English, "e")] {
                for (capture, state) in [
                    (Capture::Paused, "paused"),
                    (Capture::CannotType, "cannot-type"),
                ] {
                    write_png(
                        Icon {
                            capture,
                            ..icon(language)
                        },
                        SCALE,
                        &format!("/tmp/gokeys-icon-{name}-{state}.png"),
                    );
                }
            }
            write_png(
                Icon {
                    template: true,
                    ..icon(Language::English)
                },
                SCALE,
                "/tmp/gokeys-icon-e-template.png",
            );
        }
    }

    /// Encode the rendered icon as PNG (ImageIO through `NSBitmapImageRep`) and
    /// write it to `path`.
    unsafe fn write_png(icon: Icon, scale: f64, path: &str) {
        unsafe {
            let cg_image = render(icon, scale);
            assert!(!cg_image.is_null(), "rendered {path}");
            let class = ffi::lookup_class(c"NSBitmapImageRep".as_ptr());
            let allocated = send0(class, ffi::lookup_selector(c"alloc".as_ptr()));
            let init: extern "C" fn(
                ffi::ObjcObject,
                ffi::ObjcSel,
                ffi::CGImageRef,
            ) -> ffi::ObjcObject = std::mem::transmute(ffi::objc_msgSend as *const ());
            let rep = init(
                allocated,
                ffi::lookup_selector(c"initWithCGImage:".as_ptr()),
                cg_image,
            );
            ffi::CGImageRelease(cg_image);
            assert!(!rep.is_null(), "bitmap rep for {path}");
            // NSBitmapImageFileTypePNG = 4.
            let encode: extern "C" fn(
                ffi::ObjcObject,
                ffi::ObjcSel,
                usize,
                ffi::ObjcObject,
            ) -> ffi::ObjcObject = std::mem::transmute(ffi::objc_msgSend as *const ());
            let data = encode(
                rep,
                ffi::lookup_selector(c"representationUsingType:properties:".as_ptr()),
                4,
                std::ptr::null_mut(),
            );
            assert!(!data.is_null(), "PNG data for {path}");
            let target = CString::new(path).unwrap();
            let write: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject, bool) -> bool =
                std::mem::transmute(ffi::objc_msgSend as *const ());
            let wrote = write(
                data,
                ffi::lookup_selector(c"writeToFile:atomically:".as_ptr()),
                nsstring(target.as_c_str()),
                true,
            );
            assert!(wrote, "wrote {path}");
        }
    }

    #[test]
    fn the_label_names_the_language() {
        assert_eq!(icon(Language::Vietnamese).label(), "Tiếng Việt");
        assert_eq!(icon(Language::English).label(), "Tiếng Anh");
    }

    #[test]
    fn the_image_is_eighteen_points() {
        unsafe {
            let image = image(icon(Language::Vietnamese));
            assert!(!image.is_null());
            let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::CGSize =
                std::mem::transmute(ffi::objc_msgSend as *const ());
            let size = send(image, ffi::lookup_selector(c"size".as_ptr()));
            assert_eq!(
                size,
                ffi::CGSize {
                    width: 18.0,
                    height: 18.0
                }
            );
        }
    }
}
