//! The emergency sheet as a PDF, and that PDF in the print dialog of macOS.
//!
//! CoreText and CoreGraphics are C interfaces, and their bindings mark most
//! calls as unsafe. There are 9 unsafe blocks. One makes the PDF context
//! over memory it keeps alive itself, one makes the font from the file in
//! the app, and one takes an AppKit font for a CoreText one, which Apple
//! documents as the same object. Three break text into lines, measure them
//! and draw them, one makes the rounded box. They pass on objects made here
//! and null where Apple allows it, and keep no pointer. The last two open the
//! print dialog. One makes the object that AppKit tells how it ended, whose
//! class is declared with two unsafe attributes, and the other one hands it
//! over. Every dialog has an object of its own. The main thread keeps it until
//! AppKit has called it, and all it does is pass on whether something was
//! printed.
//!
//! What is drawn comes from `app::start::sheet`, which has no place for a
//! password. Printing is not compiled into the unit tests.

#![allow(unsafe_code)]

#[cfg(not(test))]
use objc2::{MainThreadMarker, rc::Retained};
#[cfg(not(test))]
use objc2_app_kit::{NSApplication, NSView, NSWindow};
use objc2_app_kit::{NSFont, NSFontWeightRegular, NSFontWeightSemibold};
use objc2_core_foundation::{
    CFAttributedString, CFData, CFDictionary, CFMutableData, CFRange, CFRetained, CFString, CFType,
    CGAffineTransform, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGColor, CGContext, CGDataConsumer, CGLineCap, CGPDFContextBeginPage, CGPDFContextClose,
    CGPDFContextCreate, CGPDFContextEndPage, CGPath, kCGPDFContextCreator, kCGPDFContextTitle,
};
use objc2_core_text::{
    CTFont, CTFontManagerCreateFontDescriptorFromData, CTLine, CTTypesetter, kCTFontAttributeName,
    kCTForegroundColorAttributeName,
};

#[cfg(not(test))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::app::start::sheet::{self, Canvas, EmergencySheet, Look, Paper};

const MONO: &[u8] = include_bytes!("../../assets/fonts/AtkinsonHyperlegibleMono-Regular.ttf");

/// `paper.ink`, `paper.ink_2` and `paper.line` of the design.
const INK: [u8; 3] = [0x1E, 0x1A, 0x16];
const QUIET: [u8; 3] = [0x5F, 0x57, 0x4D];
const LINE: [u8; 3] = [0x85, 0x7D, 0x71];

/// One page. `None` if macOS has no memory for it.
pub fn pdf(sheet: &EmergencySheet, paper: Paper) -> Option<Vec<u8>> {
    let data = CFMutableData::new(None, 0)?;
    let (width, height) = paper.size();
    let context = begin(&data, width, height)?;
    // The page counts from the top, a PDF from the bottom.
    CGContext::translate_ctm(Some(&context), 0.0, f64::from(height));
    CGContext::scale_ctm(Some(&context), 1.0, -1.0);
    sheet::draw(sheet, paper, &mut Page::new(context.clone())?);
    CGPDFContextEndPage(Some(&context));
    CGPDFContextClose(Some(&context));
    Some(data.to_vec())
}

/// A PDF that is written into `data`, on its first page.
fn begin(data: &CFMutableData, width: f32, height: f32) -> Option<CFRetained<CGContext>> {
    let bounds = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(f64::from(width), f64::from(height)),
    );
    let title = CFString::from_str(&crate::tr!("start.paper.title"));
    let creator = CFString::from_static_str("FerrisPass");
    let consumer = CGDataConsumer::with_cf_data(Some(data))?;
    // SAFETY: the keys are constants of the framework and the values are the
    // strings it documents for them. `bounds` is read during the call. The
    // context keeps the consumer, and that one the data. A page without
    // entries of its own is as large as `bounds`.
    unsafe {
        let about = CFDictionary::<CFString, CFString>::from_slices(
            &[kCGPDFContextTitle, kCGPDFContextCreator],
            &[&title, &creator],
        );
        let context = CGPDFContextCreate(Some(&consumer), &bounds, Some(about.as_opaque()))?;
        CGPDFContextBeginPage(Some(&context), None);
        Some(context)
    }
}

struct Page {
    context: CFRetained<CGContext>,
    mono: CFRetained<CTFont>,
}

impl Page {
    fn new(context: CFRetained<CGContext>) -> Option<Self> {
        let data = CFData::from_static_bytes(MONO);
        // SAFETY: the data is a font of ours, and a null matrix means none.
        let mono = unsafe {
            let descriptor = CTFontManagerCreateFontDescriptorFromData(&data)?;
            CTFont::with_font_descriptor(
                &descriptor,
                f64::from(Look::Mono.size().0),
                std::ptr::null(),
            )
        };
        Some(Self { context, mono })
    }

    fn font(&self, look: Look) -> CFRetained<CTFont> {
        if look == Look::Mono {
            return self.mono.clone();
        }
        // SAFETY: the weights are constants of AppKit. NSFont and CTFont are
        // toll-free bridged, so the retained object is both.
        unsafe {
            let weight = if look.is_bold() {
                NSFontWeightSemibold
            } else {
                NSFontWeightRegular
            };
            let font = NSFont::systemFontOfSize_weight(f64::from(look.size().0), weight);
            let font: &NSFont = &font;
            CFRetained::retain(std::ptr::NonNull::from(font).cast::<CTFont>())
        }
    }

    /// `text` broken into lines of `width`.
    fn lines(&self, text: &str, look: Look, width: f32) -> Vec<CFRetained<CTLine>> {
        let string = CFString::from_str(text);
        let font = self.font(look);
        let color = color(if look.is_quiet() { QUIET } else { INK });
        let font: &CFType = font.as_ref();
        let color: &CFType = color.as_ref();
        // SAFETY: the attributes hold what CoreText documents for their
        // names, and every range lies within the string.
        unsafe {
            let attributes = CFDictionary::<CFString, CFType>::from_slices(
                &[kCTFontAttributeName, kCTForegroundColorAttributeName],
                &[font, color],
            );
            let Some(styled) =
                CFAttributedString::new(None, Some(&string), Some(attributes.as_opaque()))
            else {
                return Vec::new();
            };
            let setter = CTTypesetter::with_attributed_string(&styled);
            let length = string.length();
            let mut lines = Vec::new();
            let mut start = 0;
            while start < length {
                let count = setter
                    .suggest_line_break(start, f64::from(width))
                    .clamp(1, length - start);
                lines.push(setter.line(CFRange::new(start, count)));
                start += count;
            }
            lines
        }
    }

    fn set_line(&self, width: f64, color_: [u8; 3]) {
        CGContext::set_stroke_color_with_color(Some(&self.context), Some(&color(color_)));
        CGContext::set_line_width(Some(&self.context), width);
    }
}

fn color(rgb: [u8; 3]) -> CFRetained<CGColor> {
    let [red, green, blue] = rgb.map(|part| f64::from(part) / 255.0);
    CGColor::new_srgb(red, green, blue, 1.0)
}

impl Canvas for Page {
    fn width(&mut self, text: &str, look: Look) -> f32 {
        let lines = self.lines(text, look, f32::MAX);
        let widths = lines.iter().map(|line| {
            // SAFETY: CoreText takes null for a measure nobody asks for.
            unsafe {
                let null = std::ptr::null_mut();
                line.typographic_bounds(null, null, null) - line.trailing_whitespace_width()
            }
        });
        widths.fold(0.0, f64::max) as f32
    }

    fn height(&mut self, text: &str, look: Look, width: f32) -> f32 {
        self.lines(text, look, width).len() as f32 * look.size().1
    }

    fn text(&mut self, text: &str, look: Look, left: f32, top: f32, width: f32) {
        let font = self.font(look);
        let height = f64::from(look.size().1);
        let context = &*self.context;
        // Letters stand upright although the page is turned over.
        let upright = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        let mut top = f64::from(top);
        for line in self.lines(text, look, width) {
            // SAFETY: both only read the font, and the line is drawn into a
            // context that is alive.
            unsafe {
                let (ascent, descent) = (font.ascent(), font.descent());
                let baseline = top + (height - ascent - descent) / 2.0 + ascent;
                CGContext::set_text_matrix(Some(context), upright);
                CGContext::set_text_position(Some(context), f64::from(left), baseline);
                line.draw(context);
            }
            top += height;
        }
    }

    fn line(&mut self, left: f32, right: f32, y: f32) {
        self.set_line(1.0, LINE);
        CGContext::set_line_cap(Some(&self.context), CGLineCap::Butt);
        CGContext::move_to_point(Some(&self.context), f64::from(left), f64::from(y));
        CGContext::add_line_to_point(Some(&self.context), f64::from(right), f64::from(y));
        CGContext::stroke_path(Some(&self.context));
    }

    fn frame(&mut self, left: f32, top: f32, width: f32, height: f32) {
        const STROKE: f64 = 1.5;
        self.set_line(STROKE, INK);
        let inside = CGRect::new(
            CGPoint::new(
                f64::from(left) + STROKE / 2.0,
                f64::from(top) + STROKE / 2.0,
            ),
            CGSize::new(f64::from(width) - STROKE, f64::from(height) - STROKE),
        );
        let radius = 8.0 - STROKE / 2.0;
        // SAFETY: the radius fits twice into both sides, and a null matrix
        // means none.
        let path = unsafe { CGPath::with_rounded_rect(inside, radius, radius, std::ptr::null()) };
        CGContext::add_path(Some(&self.context), Some(&path));
        CGContext::stroke_path(Some(&self.context));
    }

    /// The closed chest of the menu bar, in its 18 units.
    fn chest(&mut self, left: f32, top: f32, size: f32) {
        let context = Some(&*self.context);
        CGContext::save_g_state(context);
        CGContext::translate_ctm(context, f64::from(left), f64::from(top));
        let scale = f64::from(size) / 18.0;
        CGContext::scale_ctm(context, scale, scale);
        self.set_line(1.5, INK);
        CGContext::set_line_cap(context, CGLineCap::Round);
        CGContext::move_to_point(context, 3.25, 12.75);
        CGContext::add_curve_to_point(context, 3.25, 8.6, 5.8, 5.25, 9.0, 5.25);
        CGContext::add_curve_to_point(context, 12.2, 5.25, 14.75, 8.6, 14.75, 12.75);
        CGContext::move_to_point(context, 2.25, 12.75);
        CGContext::add_line_to_point(context, 15.75, 12.75);
        CGContext::stroke_path(context);
        CGContext::set_fill_color_with_color(context, Some(&color(INK)));
        let hole = CGRect::new(CGPoint::new(7.9, 8.15), CGSize::new(2.2, 2.2));
        CGContext::fill_ellipse_in_rect(context, hole);
        CGContext::restore_g_state(context);
    }

    fn shrink(&mut self, scale: f32, left: f32) {
        CGContext::translate_ctm(Some(&self.context), f64::from(left), 0.0);
        CGContext::scale_ctm(Some(&self.context), f64::from(scale), f64::from(scale));
    }
}

/// The paper macOS prints on unless somebody says otherwise.
#[cfg(not(test))]
pub fn paper() -> Paper {
    let size = objc2_app_kit::NSPrintInfo::sharedPrintInfo().paperSize();
    Paper::nearest(size.width as f32)
}

/// The window of macOS behind `window`.
#[cfg(not(test))]
pub fn window_of(window: &gpui::Window) -> Option<Retained<NSWindow>> {
    view_of(window)?.window()
}

/// The view GPUI draws `window` in. GPUI gives away a pointer to it. The view
/// is looked for in the windows of the app and compared, so nothing here has to
/// trust that pointer.
#[cfg(not(test))]
pub fn view_of(window: &gpui::Window) -> Option<Retained<NSView>> {
    let mtm = MainThreadMarker::new()?;
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(drawn_in) = handle.as_raw() else {
        return None;
    };
    let drawn_in = drawn_in.ns_view.as_ptr().cast_const();
    let is_it = |view: &NSView| std::ptr::eq(std::ptr::from_ref(view).cast(), drawn_in);
    let windows = NSApplication::sharedApplication(mtm).windows();
    windows.iter().find_map(|window| {
        let content = window.contentView()?;
        if is_it(&content) {
            return Some(content);
        }
        content.subviews().iter().find(|view| is_it(view))
    })
}

/// Opens the print dialog as a sheet on `window` and returns at once. What
/// comes later is whether it was printed, or saved from there.
///
/// `None` if the window is no longer on the screen or macOS cannot read the
/// PDF, and as long as another dialog is open: AppKit takes a second one for a
/// mistake in the program and ends it.
///
/// Must not be called while the app's state is borrowed: the dialog makes
/// the window tell GPUI that it is no longer in front.
#[cfg(not(test))]
pub fn print(
    pdf: &[u8],
    paper: Paper,
    title: &str,
    window: Retained<NSWindow>,
) -> Option<async_channel::Receiver<bool>> {
    dialog::open(pdf, paper, title, window)
}

#[cfg(not(test))]
mod dialog {
    use std::cell::RefCell;
    use std::ffi::c_void;

    use async_channel::{Receiver, Sender};
    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{
        AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class,
        msg_send, sel,
    };
    use objc2_app_kit::{
        NSImage, NSImageView, NSPrintInfo, NSPrintOperation, NSPrintingPaginationMode, NSWindow,
    };
    use objc2_foundation::{NSCopying as _, NSData, NSSize, NSString};

    use super::Paper;

    /// A dialog that has not ended yet, as far as AppKit has said.
    struct Open {
        delegate: Retained<Delegate>,
        window: Retained<NSWindow>,
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and the class has
        // no destructor of its own.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "FerrisPassPrintDelegate"]
        #[ivars = Sender<bool>]
        struct Delegate;

        impl Delegate {
            // SAFETY: these are the arguments AppKit documents for the
            // selector. The last one is the null from below.
            #[unsafe(method(printOperationDidRun:success:contextInfo:))]
            fn did_run(&self, _: &NSPrintOperation, success: bool, _: *mut c_void) {
                // Nobody may be waiting any more.
                let _ = self.ivars().try_send(success);
                let ended = OPEN.with_borrow_mut(|open| {
                    let own = |it: &Open| std::ptr::eq(&*it.delegate, self);
                    let at = open.iter().position(own)?;
                    Some(open.swap_remove(at))
                });
                // Nothing is borrowed here any more: a window that goes away
                // can call back. This object is in use until the end of the
                // call, so macOS lets go of it after that.
                if let Some(ended) = ended {
                    let _ = Retained::autorelease_ptr(ended.delegate);
                }
            }
        }
    );

    thread_local! {
        /// AppKit does not keep the objects alive. One whose dialog went away
        /// with its window stays here, in case AppKit still calls it.
        static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    }

    fn delegate(answer: Sender<bool>, mtm: MainThreadMarker) -> Retained<Delegate> {
        let this = Delegate::alloc(mtm).set_ivars(answer);
        // SAFETY: NSObject's init takes the new object and returns it.
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn open(
        pdf: &[u8],
        paper: Paper,
        title: &str,
        window: Retained<NSWindow>,
    ) -> Option<Receiver<bool>> {
        let mtm = MainThreadMarker::new()?;
        let is_open = |open: &Open| open.window.isVisible();
        if !window.isVisible()
            || OPEN.with_borrow(|open| open.iter().any(is_open))
            || window.attachedSheet().is_some()
            || NSPrintOperation::currentOperation(mtm).is_some()
        {
            return None;
        }
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(pdf))?;
        let (width, height) = paper.size();
        let size = NSSize::new(f64::from(width), f64::from(height));
        image.setSize(size);
        let view = NSImageView::imageViewWithImage(&image, mtm);
        view.setFrameSize(size);

        let info = NSPrintInfo::sharedPrintInfo().copy();
        info.setPaperSize(size);
        // The page brings its own margins.
        info.setLeftMargin(0.0);
        info.setRightMargin(0.0);
        info.setTopMargin(0.0);
        info.setBottomMargin(0.0);
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Fit);
        let operation = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
        operation.setJobTitle(Some(&NSString::from_str(title)));

        let (answer, answers) = async_channel::bounded(1);
        let delegate = delegate(answer, mtm);
        let open = Open {
            delegate: delegate.clone(),
            window: window.clone(),
        };
        OPEN.with_borrow_mut(|all| all.push(open));
        // SAFETY: the delegate is kept until it was called, and answers the
        // selector, see above. AppKit keeps the operation until the dialog
        // is done.
        unsafe {
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                &window,
                Some(&delegate),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                std::ptr::null_mut(),
            );
        }
        Some(answers)
    }
}

#[cfg(test)]
mod tests;
