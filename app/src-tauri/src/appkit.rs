//! Pictures drawn with AppKit: the menu bar item's label as a template image, SF Symbols and app
//! icons as PNG data for the interface.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBitmapImageFileType, NSBitmapImageRep,
    NSCompositingOperation, NSDeviceRGBColorSpace, NSEvent, NSFont, NSFontAttributeName,
    NSFontWeight, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSGraphicsContext,
    NSImage, NSImageSymbolConfiguration, NSScreen, NSWorkspace,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};

use crate::settings::MenuBarLabel;

/// The menu bar's height in points; the label image is this tall.
const BAR_HEIGHT: f64 = 22.0;
const LABEL_SCALE: f64 = 2.0;
const STACKED_FONT: f64 = 9.5;
const STACKED_SPACING: f64 = -1.0;
const LINE_FONT: f64 = 12.0;
const LINE_SPACING: f64 = 6.0;
const ICON_STYLE_SYMBOL: (&str, f64) = ("arrow.up.arrow.down.circle", 14.0);
const COSTLY_SYMBOL: (&str, f64) = ("personalhotspot", 11.0);
const COSTLY_SPACING: f64 = 3.0;
/// Symbols and app icons are drawn this many pixels a side, enough for 3x at the largest size shown.
const PICTURE_PIXELS: f64 = 132.0;
const FALLBACK_APP_SYMBOL: &str = "terminal";

/// A bitmap of `size` points at `scale` pixels per point, filled by `draw` in point coordinates.
fn bitmap(size: NSSize, scale: f64, draw: impl FnOnce()) -> Option<Retained<NSBitmapImageRep>> {
    let pixels = |points: f64| (points * scale).ceil().max(1.0) as isize;
    // SAFETY: null planes ask AppKit to allocate the pixel buffer; the other arguments describe 8-bit RGBA.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixels(size.width),
            pixels(size.height),
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }?;
    rep.setSize(size);
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    draw();
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    Some(rep)
}

fn png(rep: &NSBitmapImageRep) -> Option<Vec<u8>> {
    // SAFETY: an empty property dictionary holds no values of a wrong type.
    unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .map(|data| data.to_vec())
}

fn symbol(name: &str, point_size: f64, weight: NSFontWeight) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?
        .imageWithSymbolConfiguration(
            &NSImageSymbolConfiguration::configurationWithPointSize_weight(point_size, weight),
        )
}

fn draw_image(image: &NSImage, rect: NSRect) {
    image.drawInRect_fromRect_operation_fraction(
        rect,
        NSRect::ZERO,
        NSCompositingOperation::SourceOver,
        1.0,
    );
}

/// Draws `image` as large as fits a square of `PICTURE_PIXELS`, centred, and returns it as a PNG.
fn picture(image: &NSImage) -> Option<Vec<u8>> {
    let side = PICTURE_PIXELS;
    let size = image.size();
    let scale = (side / size.width).min(side / size.height);
    let (width, height) = (size.width * scale, size.height * scale);
    let rect = NSRect::new(
        NSPoint::new((side - width) / 2.0, (side - height) / 2.0),
        NSSize::new(width, height),
    );
    png(&*bitmap(NSSize::new(side, side), 1.0, || {
        draw_image(image, rect)
    })?)
}

/// An SF Symbol as a black-on-clear PNG, for the interface to use as a mask; `None` if macOS has no
/// symbol of that name.
pub fn symbol_png(name: &str) -> Option<Vec<u8>> {
    picture(&*symbol(name, 64.0, unsafe { NSFontWeightRegular })?)
}

/// The Finder icon of the file at `path` as a PNG, or the terminal symbol when there is no such file.
pub fn app_icon_png(path: Option<&str>) -> Option<Vec<u8>> {
    match path.filter(|path| std::path::Path::new(path).exists()) {
        Some(path) => {
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
            picture(&icon)
        }
        None => symbol_png(FALLBACK_APP_SYMBOL),
    }
}

fn text(string: &str, font: &NSFont) -> Retained<NSAttributedString> {
    let attributes: Retained<NSDictionary<NSString, AnyObject>> =
        NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font.as_ref()]);
    // SAFETY: the font attribute's value is an `NSFont`, as AppKit expects.
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(string),
            Some(&attributes),
        )
    }
}

/// A label laid out in points from the image's bottom left: where each piece of text and symbol goes.
struct Layout {
    size: NSSize,
    texts: Vec<(Retained<NSAttributedString>, NSPoint)>,
    symbols: Vec<(Retained<NSImage>, NSRect)>,
}

/// Lays the label out the way the menu bar shows it. Every text sits right-aligned in the width of
/// the widest text it can show, so the item keeps its width while the numbers change.
fn layout(label: &MenuBarLabel, costly: bool) -> Layout {
    let mut made = Layout {
        size: NSSize::new(0.0, BAR_HEIGHT),
        texts: Vec::new(),
        symbols: Vec::new(),
    };
    let place_symbol =
        |made: &mut Layout, (name, point_size): (&str, f64), weight, box_width: Option<f64>| {
            let Some(image) = symbol(name, point_size, weight) else {
                return;
            };
            let size = image.size();
            let width = box_width.unwrap_or(size.width);
            let origin = NSPoint::new(
                made.size.width + (width - size.width) / 2.0,
                (BAR_HEIGHT - size.height) / 2.0,
            );
            made.symbols.push((image, NSRect::new(origin, size)));
            made.size.width += width;
        };
    if costly {
        place_symbol(
            &mut made,
            COSTLY_SYMBOL,
            unsafe { NSFontWeightSemibold },
            None,
        );
        made.size.width += COSTLY_SPACING;
    }
    if label.lines.is_empty() {
        place_symbol(
            &mut made,
            ICON_STYLE_SYMBOL,
            unsafe { NSFontWeightMedium },
            Some(BAR_HEIGHT),
        );
        return made;
    }
    let font = if label.stacked {
        NSFont::monospacedDigitSystemFontOfSize_weight(STACKED_FONT, unsafe {
            NSFontWeightSemibold
        })
    } else {
        NSFont::monospacedDigitSystemFontOfSize_weight(LINE_FONT, unsafe { NSFontWeightMedium })
    };
    let pieces: Vec<_> = label
        .lines
        .iter()
        .map(|line| (text(&line.text, &font), text(&line.widest, &font).size()))
        .collect();
    let left = made.size.width;
    if label.stacked {
        let width = pieces
            .iter()
            .map(|(_, widest)| widest.width)
            .fold(0.0, f64::max);
        let height = pieces.iter().map(|(_, widest)| widest.height).sum::<f64>()
            + STACKED_SPACING * (pieces.len() as f64 - 1.0);
        let mut top = (BAR_HEIGHT + height) / 2.0;
        for (shown, widest) in pieces {
            let x = left + width - shown.size().width;
            made.texts
                .push((shown, NSPoint::new(x, top - widest.height)));
            top -= widest.height + STACKED_SPACING;
        }
        made.size.width += width;
    } else {
        for (index, (shown, widest)) in pieces.into_iter().enumerate() {
            if index > 0 {
                made.size.width += LINE_SPACING;
            }
            let x = made.size.width + widest.width - shown.size().width;
            made.texts
                .push((shown, NSPoint::new(x, (BAR_HEIGHT - widest.height) / 2.0)));
            made.size.width += widest.width;
        }
    }
    made
}

fn draw(layout: &Layout) {
    for (shown, at) in &layout.texts {
        shown.drawAtPoint(*at);
    }
    for (image, rect) in &layout.symbols {
        draw_image(image, *rect);
    }
}

/// The menu bar label as a template image: RGBA pixels at 2x with their width and height.
pub fn menu_bar_image(label: &MenuBarLabel, costly: bool) -> Option<(Vec<u8>, u32, u32)> {
    let layout = layout(label, costly);
    let rep = bitmap(layout.size, LABEL_SCALE, || draw(&layout))?;
    let (width, height) = (rep.pixelsWide() as usize, rep.pixelsHigh() as usize);
    let stride = rep.bytesPerRow() as usize;
    // SAFETY: AppKit owns a buffer of `bytesPerRow * pixelsHigh` bytes for as long as `rep` lives.
    let pixels = unsafe { std::slice::from_raw_parts(rep.bitmapData(), stride * height) };
    let rgba = pixels
        .chunks(stride)
        .flat_map(|row| &row[..width * 4])
        .copied()
        .collect();
    Some((rgba, width as u32, height as u32))
}

/// A screen and a point of its menu bar, in points measured from the top left of the main screen.
/// The point is where the mouse pointer is, or the middle of a menu bar item that was not clicked.
pub struct PointerScreen {
    pub left: f64,
    pub right: f64,
    pub menu_bar_bottom: f64,
    pub scale: f64,
    pub pointer_x: f64,
}

/// The first screen `point_on` gives a point for, from the screen's frame and scale; `None` off the
/// main thread.
fn screen_with(point_on: impl Fn(NSRect, f64) -> Option<f64>) -> Option<PointerScreen> {
    let screens = NSScreen::screens(MainThreadMarker::new()?);
    let main_height = screens.firstObject()?.frame().size.height;
    screens.iter().find_map(|screen| {
        let frame = screen.frame();
        let scale = screen.backingScaleFactor();
        let visible = screen.visibleFrame();
        point_on(frame, scale).map(|pointer_x| PointerScreen {
            left: frame.origin.x,
            right: frame.origin.x + frame.size.width,
            menu_bar_bottom: main_height - (visible.origin.y + visible.size.height),
            scale,
            pointer_x,
        })
    })
}

/// The screen under the mouse pointer, or `None` off the main thread or between screens.
pub fn pointer_screen() -> Option<PointerScreen> {
    let pointer = NSEvent::mouseLocation();
    screen_with(|frame, _| {
        let inside = (frame.origin.x..=frame.origin.x + frame.size.width).contains(&pointer.x)
            && (frame.origin.y..=frame.origin.y + frame.size.height).contains(&pointer.y);
        inside.then_some(pointer.x)
    })
}

/// The screen a menu bar item is on, with the item's middle as the point. `reported_x` and
/// `reported_width` are the item's left edge and width in that screen's pixels.
pub fn item_screen(reported_x: f64, reported_width: f64) -> Option<PointerScreen> {
    screen_with(|frame, scale| {
        let middle = (reported_x + reported_width / 2.0) / scale;
        (frame.origin.x..frame.origin.x + frame.size.width)
            .contains(&middle)
            .then_some(middle)
    })
}

/// Hands the active role to the Dock for a moment. A menu bar app that has just become a regular app
/// shows its menus, but they do not open until it is activated afresh; the caller does that next.
pub fn yield_to_dock() {
    let dock = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(
        &objc2_foundation::NSString::from_str("com.apple.dock"),
    );
    if let Some(dock) = dock.firstObject() {
        dock.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MenuBarStyle, Settings};

    fn label(style: MenuBarStyle, bits: bool, down: i64, up: i64) -> MenuBarLabel {
        let settings = Settings {
            menu_bar_style: style,
            speed_in_bits: bits,
            ..Settings::default()
        };
        settings.menu_bar_label(down, up, || "4.9 GB".to_string())
    }

    /// Also writes each label on white to the folder named by `BANDWISE_MENU_BAR_DIR`, for a look.
    #[test]
    fn every_style_keeps_its_width_as_the_numbers_change() {
        let folder = std::env::var_os("BANDWISE_MENU_BAR_DIR").map(std::path::PathBuf::from);
        let styles = [
            (MenuBarStyle::Stacked, "stacked"),
            (MenuBarStyle::Inline, "inline"),
            (MenuBarStyle::Download, "download"),
            (MenuBarStyle::Today, "today"),
            (MenuBarStyle::Icon, "icon"),
        ];
        for (style, name) in styles {
            for (bits, costly) in [(true, false), (false, false), (true, true)] {
                let busy = label(style, bits, 687_500, 287_500);
                let (pixels, width, height) = menu_bar_image(&busy, costly).expect("image");
                assert_eq!(height, 44);
                assert_eq!(pixels.len(), (width * height * 4) as usize);
                assert!(
                    pixels.chunks(4).any(|pixel| pixel[3] > 0),
                    "{name} is blank"
                );
                let idle = label(style, bits, 0, 12_499_999);
                let (_, idle_width, _) = menu_bar_image(&idle, costly).expect("image");
                assert_eq!(width, idle_width, "{name} changes width");

                let Some(folder) = &folder else { continue };
                let layout = layout(&busy, costly);
                let rep = bitmap(layout.size, LABEL_SCALE, || {
                    objc2_app_kit::NSColor::whiteColor().set();
                    objc2_app_kit::NSRectFill(NSRect::new(NSPoint::new(0.0, 0.0), layout.size));
                    draw(&layout);
                })
                .expect("bitmap");
                let unit = if bits { "mbps" } else { "mbs" };
                let mark = if costly { "-costly" } else { "" };
                std::fs::write(
                    folder.join(format!("menubar-{name}-{unit}{mark}.png")),
                    png(&rep).expect("png"),
                )
                .expect("write");
            }
        }
    }

    #[test]
    fn symbols_and_app_icons_are_pngs() {
        const PNG_HEADER: &[u8] = b"\x89PNG";
        assert!(
            symbol_png("sun.max")
                .expect("symbol")
                .starts_with(PNG_HEADER)
        );
        assert!(symbol_png("no.such.symbol.name").is_none());
        for path in [
            Some("/System/Applications/Mail.app"),
            Some("/no/such/app"),
            None,
        ] {
            assert!(app_icon_png(path).expect("icon").starts_with(PNG_HEADER));
        }
    }
}
