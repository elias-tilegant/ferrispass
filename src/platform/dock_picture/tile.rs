//! The tile of a locked window in the Dock, as a view for macOS.
//!
//! `NSWindow.miniwindowImage` is the shorter way, and it does not look like a
//! window: macOS stretches that picture over the whole square and never puts the
//! icon of the app on it. A view of its own keeps its shape. The icon is missing
//! there as well, so it is part of the view.
//!
//! The title is a label, so macOS sets it in the font of its own windows.

use std::cell::{OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::{AnyThread as _, MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{
    NSApplication, NSBitmapImageRep, NSColor, NSDockTile, NSFont, NSImage, NSImageScaling,
    NSImageView, NSTextField, NSView,
};
use objc2_foundation::{NSData, NSInteger, NSPoint, NSRect, NSSize, NSString};

use super::Shows;
use super::drawing::{self, Area, ICON, SIDES, TILE, TITLE, TITLE_SIZE};
use crate::ui::ds::Mode;

/// How wide and how high a tile is, in points.
const POINTS: f64 = 128.0;

/// Marks the drawing in one of these views. A tile that nobody has given a view
/// has none, and no view of macOS has this tag.
const OURS: NSInteger = 0x4C4F_434B;

/// Whether `tile` has the view of a locked window. That it was drawn is another
/// matter, see [`draw`].
pub(super) fn is_covered(tile: &NSDockTile, mtm: MainThreadMarker) -> bool {
    tile.contentView(mtm).is_some_and(|view| is_ours(&view))
}

pub fn is_ours(view: &NSView) -> bool {
    view.viewWithTag(OURS).is_some()
}

/// From here on `tile` shows the locked window, whatever its own window is.
pub(super) fn cover(tile: &NSDockTile, shows: &Shows, mtm: MainThreadMarker) {
    let icon = NSApplication::sharedApplication(mtm).applicationIconImage();
    tile.setContentView(Some(&view(shows, icon.as_deref(), mtm)));
    tile.display();
}

/// Draws a covered `tile`. As long as the Dock has none for the window, which is
/// so on the way there, macOS draws nothing and does not say so. A Dock that was
/// started again gets it from macOS.
pub(super) fn draw(tile: &NSDockTile) {
    tile.display();
}

/// Leaves `tile` to its window again: without a view macOS has the Dock take a
/// new picture of the window.
pub(super) fn uncover(tile: &NSDockTile) {
    tile.setContentView(None);
    tile.display();
}

/// Does once what a lock needs, where nobody sees it. The first time macOS has
/// to read the icon and the font.
pub(super) fn prepare(shows: &Shows, mtm: MainThreadMarker) {
    thread_local! {
        static READY: RefCell<Option<Shows>> = const { RefCell::new(None) };
    }
    if READY.with_borrow(|ready| ready.as_ref() == Some(shows)) {
        return;
    }
    let icon = NSApplication::sharedApplication(mtm).applicationIconImage();
    let view = view(shows, icon.as_deref(), mtm);
    if let Some(picture) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) {
        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &picture);
    }
    READY.set(Some(shows.clone()));
}

/// The view, with `icon` for the app. It has the size of a tile and counts in the
/// units of the drawing, from below as AppKit does. In it are the drawing, the
/// title if that fits, and the icon.
pub fn view(shows: &Shows, icon: Option<&NSImage>, mtm: MainThreadMarker) -> Retained<NSView> {
    let square = |side: f64| NSRect::new(NSPoint::ZERO, NSSize::new(side, side));
    let whole = NSView::initWithFrame(NSView::alloc(mtm), square(POINTS));
    whole.setBoundsSize(square(TILE.into()).size);
    let image = |image: &NSImage, frame: NSRect| {
        let view = NSImageView::imageViewWithImage(image, mtm);
        view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        view.setFrame(frame);
        whole.addSubview(&view);
        view
    };
    image(&picture(shows.mode), square(TILE.into())).setTag(OURS);
    if let Some(title) = title(shows, mtm) {
        whole.addSubview(&title);
    }
    if let Some(icon) = icon {
        image(icon, from_below(ICON));
    }
    whole
}

fn from_below(area: Area) -> NSRect {
    let bottom = TILE - area.top - area.height;
    NSRect::new(
        NSPoint::new(area.left.into(), bottom.into()),
        NSSize::new(area.width.into(), area.height.into()),
    )
}

fn title(shows: &Shows, mtm: MainThreadMarker) -> Option<Retained<NSTextField>> {
    let label = NSTextField::labelWithString(&NSString::from_str(&shows.title), mtm);
    let wide = |size: f32| {
        label.setFont(Some(&NSFont::boldSystemFontOfSize(size.into())));
        label.sizeToFit();
        label.frame().size.width as f32
    };
    let size = drawing::title_size(wide(TITLE_SIZE))?;
    if size < TITLE_SIZE {
        wide(size);
    }
    let [_, r, g, b] = shows.mode.colors().text_primary.rgb.to_be_bytes();
    let [r, g, b] = [r, g, b].map(|channel| f64::from(channel) / 255.0);
    label.setTextColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
        r, g, b, 1.0,
    )));
    let NSSize { width, height } = label.frame().size;
    label.setFrameOrigin(NSPoint::new(
        f64::from(TITLE.0) - width / 2.0,
        f64::from(TILE - TITLE.1) - height / 2.0,
    ));
    Some(label)
}

/// The drawing for `mode`. An empty picture if macOS does not read it: the tile
/// is covered all the same.
fn picture(mode: Mode) -> Retained<NSImage> {
    thread_local! {
        static READ: [OnceCell<Retained<NSImage>>; Mode::ALL.len()] =
            const { [const { OnceCell::new() }; Mode::ALL.len()] };
    }
    READ.with(|read| {
        let read = read[mode as usize].get_or_init(|| {
            let size = NSSize::new(TILE.into(), TILE.into());
            let image = NSImage::initWithSize(NSImage::alloc(), size);
            for side in SIDES {
                let png = NSData::with_bytes(drawing::png(mode, side));
                if let Some(rep) = NSBitmapImageRep::imageRepWithData(&png) {
                    rep.setSize(size);
                    image.addRepresentation(&rep);
                }
            }
            image
        });
        read.clone()
    })
}
