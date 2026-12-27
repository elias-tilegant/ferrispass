//! The emergency sheet: one page that tells somebody else, or the same person
//! years later, where the passwords are and how to get at them.
//!
//! The master password is written on it by hand. Nothing here takes one, so
//! none can end up on the paper, in the PDF or in the queue of a printer.
//! That also makes the sheet something to print again at any time.
//!
//! This decides what stands where. `platform::paper` draws it.

use std::path::{Path, PathBuf};

use chrono::NaiveDate;

use super::place::{Folders, Start};
use crate::i18n::{current_language, fmt};
use crate::tr;
use crate::ui::vm::readable::cleaned;

/// What has to be known for the sheet of one vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmergencySheet {
    file: PathBuf,
    kept: Kept,
    /// What macOS calls this Mac.
    mac: String,
    printed: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kept {
    ThisMac,
    /// In these folders of iCloud Drive, with a copy on this Mac.
    ICloudDrive(Vec<String>),
    /// On a disk or a stick, in these folders. The first one is its name.
    Disk(Vec<String>),
}

impl EmergencySheet {
    /// The sheet for the vault whose file is `file`: the one in iCloud Drive,
    /// and not its copy on this Mac.
    pub fn new(file: &Path, folders: &Folders, mac: String, printed: NaiveDate) -> Self {
        let kept = match folders.way_to(file) {
            (Start::ICloudDrive, names) => Kept::ICloudDrive(names),
            (Start::Computer, names) if file.starts_with("/Volumes") => Kept::Disk(names),
            (Start::Computer | Start::Home, _) => Kept::ThisMac,
        };
        Self {
            file: file.to_path_buf(),
            kept,
            mac,
            printed,
        }
    }

    pub fn is_for_icloud(&self) -> bool {
        matches!(self.kept, Kept::ICloudDrive(_))
    }

    /// What the PDF is called.
    pub fn file_name(&self) -> String {
        let vault = self.file.file_stem().unwrap_or_default();
        format!(
            "{}.pdf",
            tr!("start.paper.file", vault = vault.to_string_lossy())
        )
    }

    fn facts(&self) -> Vec<(String, String, Look)> {
        let name = cleaned(&self.file.file_name().unwrap_or_default().to_string_lossy());
        let file = tr!("start.paper.fact.file").to_string();
        let mut facts = match &self.kept {
            Kept::ThisMac => {
                let path = cleaned(&self.file.to_string_lossy());
                let mac = tr!("start.paper.fact.on_the_mac").to_string();
                vec![
                    (file, path, Look::Mono),
                    (mac, self.mac.clone(), Look::Fact),
                ]
            }
            Kept::Disk(names) => {
                let kept_in = tr!("start.paper.fact.kept_in").to_string();
                vec![
                    (file, name, Look::Mono),
                    (kept_in, cleaned(&names.join(", ")), Look::Fact),
                ]
            }
            Kept::ICloudDrive(names) => {
                let folder = match names.is_empty() {
                    true => "iCloud Drive".to_string(),
                    false => {
                        let folder = cleaned(&names.join(", "));
                        tr!("start.paper.icloud_folder", folder = folder).to_string()
                    }
                };
                vec![
                    (file, name, Look::Mono),
                    (
                        tr!("start.paper.fact.kept_in").to_string(),
                        folder,
                        Look::Fact,
                    ),
                    (
                        tr!("start.paper.fact.copy_on").to_string(),
                        self.mac.clone(),
                        Look::Fact,
                    ),
                ]
            }
        };
        facts.push((
            tr!("start.paper.fact.created_on").to_string(),
            fmt::written_date(self.printed, current_language()),
            Look::Fact,
        ));
        facts
    }

    /// The boxes to write in: title, what to write, and how many lines.
    fn boxes(&self) -> Vec<(String, String, u8)> {
        if self.is_for_icloud() {
            return vec![
                (
                    tr!("start.paper.password_icloud.title").to_string(),
                    tr!("start.paper.password_icloud.how").to_string(),
                    1,
                ),
                (
                    tr!("start.paper.apple.title").to_string(),
                    tr!("start.paper.apple.how").to_string(),
                    1,
                ),
            ];
        }
        vec![(
            tr!("start.paper.password.title").to_string(),
            tr!("start.paper.password.how").to_string(),
            2,
        )]
    }

    fn answers(&self) -> [(String, String); 4] {
        let button = tr!("start.welcome.existing.title");
        let icloud = self.is_for_icloud();
        let new_mac = if icloud {
            tr!(
                "start.paper.new_mac.icloud",
                button = button,
                address = address()
            )
        } else {
            tr!(
                "start.paper.new_mac.text",
                button = button,
                address = address()
            )
        };
        let last = if icloud {
            (
                tr!("start.paper.keep_safe.title"),
                tr!("start.paper.keep_safe.text"),
            )
        } else {
            (
                tr!("start.paper.two_things.title"),
                tr!("start.paper.two_things.text"),
            )
        };
        [
            (
                tr!("start.paper.forgotten.title"),
                tr!("start.paper.forgotten.text"),
            ),
            (tr!("start.paper.new_mac.title"), new_mac),
            (
                tr!("start.paper.without.title"),
                tr!("start.paper.without.text"),
            ),
            last,
        ]
        .map(|(title, text)| (title.to_string(), text.to_string()))
    }
}

/// Where FerrisPass comes from, as somebody types it off the paper, or off this
/// Mac on another one.
pub fn address() -> &'static str {
    let address = env!("CARGO_PKG_REPOSITORY");
    address.strip_prefix("https://").unwrap_or(address)
}

/// The paper in the printer, in points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A4,
    Letter,
}

impl Paper {
    pub fn size(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.0, 842.0),
            Self::Letter => (612.0, 792.0),
        }
    }

    /// The one of the two for paper of a size macOS names. The width tells
    /// them apart, also on the longer American paper.
    pub fn nearest(width: f32) -> Self {
        let off = |paper: Self| (paper.size().0 - width).abs();
        if off(Self::Letter) < off(Self::A4) {
            Self::Letter
        } else {
            Self::A4
        }
    }
}

/// How a text looks. The sizes are those of the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Title,
    /// The line with the name of the owner.
    Owner,
    Text,
    /// What is known about the vault.
    Fact,
    /// The file. In the typeface that keeps l, 1 and I apart.
    Mono,
    Heading,
    /// What to write in a box.
    Hint,
}

impl Look {
    /// The size of the letters and the height of a line.
    pub fn size(self) -> (f32, f32) {
        match self {
            Self::Title => (26.0, 32.0),
            Self::Owner => (15.0, 20.0),
            Self::Text | Self::Fact | Self::Mono | Self::Heading => (13.0, 18.0),
            Self::Hint => (12.0, 16.0),
        }
    }

    pub fn is_bold(self) -> bool {
        matches!(self, Self::Title | Self::Heading)
    }

    pub fn is_quiet(self) -> bool {
        matches!(self, Self::Text | Self::Hint)
    }
}

/// Something to draw on. Lengths are in points, from the top left corner.
pub trait Canvas {
    /// The width of `text` in one line.
    fn width(&mut self, text: &str, look: Look) -> f32;
    /// How high `text` gets in lines of `width`.
    fn height(&mut self, text: &str, look: Look, width: f32) -> f32;
    fn text(&mut self, text: &str, look: Look, left: f32, top: f32, width: f32);
    /// A line to write on.
    fn line(&mut self, left: f32, right: f32, y: f32);
    /// The outline of a box to write in.
    fn frame(&mut self, left: f32, top: f32, width: f32, height: f32);
    /// The chest of FerrisPass, in a square of `size`.
    fn chest(&mut self, left: f32, top: f32, size: f32);
    /// Everything after this is drawn smaller by `scale`, from `left` on.
    fn shrink(&mut self, scale: f32, left: f32);
}

const SIDE: f32 = 64.0;
/// Most printers leave some 18 points at the edge.
const BOTTOM: f32 = 40.0;
/// Where the facts stand, right of their names.
const FACTS: f32 = 100.0;

/// Draws the sheet on one page.
pub fn draw(sheet: &EmergencySheet, paper: Paper, canvas: &mut dyn Canvas) {
    let (page, height) = paper.size();
    let width = page - 2.0 * SIDE;
    let end = lay_out(sheet, width, &mut Measure(canvas));
    // A long path or the shorter American paper: the same page, a little
    // smaller. It never runs onto a second one.
    let scale = ((height - BOTTOM) / end).min(1.0);
    canvas.shrink(scale, page * (1.0 - scale) / 2.0);
    lay_out(sheet, width, canvas);
}

/// Goes down the page and says where it ends.
fn lay_out(sheet: &EmergencySheet, width: f32, canvas: &mut dyn Canvas) -> f32 {
    // With two boxes there is less room for everything else.
    let tight = sheet.is_for_icloud();
    let or = |wide: f32, narrow: f32| if tight { narrow } else { wide };
    let mut y = or(52.0, 46.0);
    let right = SIDE + width;

    canvas.chest(right - 36.0, y, 36.0);
    y += put(
        canvas,
        &tr!("start.paper.title"),
        Look::Title,
        SIDE,
        y,
        width - 48.0,
    );

    let owner = tr!("start.paper.owner");
    y += 24.0;
    let after = SIDE + canvas.width(&owner, Look::Owner) + 10.0;
    y += put(canvas, &owner, Look::Owner, SIDE, y, width);
    canvas.line(after, right, y);

    y += or(24.0, 18.0);
    y += put(canvas, &tr!("start.paper.what"), Look::Text, SIDE, y, width);

    y += 16.0;
    for (n, (name, fact, look)) in sheet.facts().into_iter().enumerate() {
        if n > 0 {
            y += or(6.0, 4.0);
        }
        put(canvas, &name, Look::Text, SIDE, y, FACTS - 8.0);
        y += put(canvas, &fact, look, SIDE + FACTS, y, width - FACTS);
    }

    let mut above = or(26.0, 20.0);
    for (title, how, lines) in sheet.boxes() {
        y += above;
        above = 10.0;
        let (left, inside) = (SIDE + 16.0, width - 32.0);
        let top = y;
        y += 13.0;
        y += put(canvas, &title, Look::Heading, left, y, inside);
        y += put(canvas, &how, Look::Hint, left, y, inside);
        // Room to write by hand above each line.
        y += or(43.0, 27.0) - 36.0;
        for _ in 0..lines {
            y += 36.0;
            canvas.line(left, right - 16.0, y);
        }
        y += 18.0;
        canvas.frame(SIDE, top, width, y - top);
    }

    let mut above = or(26.0, 20.0);
    for (title, text) in sheet.answers() {
        y += above;
        above = or(18.0, 13.0);
        y += put(canvas, &title, Look::Heading, SIDE, y, width) + 2.0;
        y += put(canvas, &text, Look::Text, SIDE, y, width);
    }
    y
}

fn put(canvas: &mut dyn Canvas, text: &str, look: Look, left: f32, top: f32, width: f32) -> f32 {
    canvas.text(text, look, left, top, width);
    canvas.height(text, look, width)
}

/// Asks how large things get and draws nothing.
struct Measure<'a>(&'a mut dyn Canvas);

impl Canvas for Measure<'_> {
    fn width(&mut self, text: &str, look: Look) -> f32 {
        self.0.width(text, look)
    }

    fn height(&mut self, text: &str, look: Look, width: f32) -> f32 {
        self.0.height(text, look, width)
    }

    fn text(&mut self, _: &str, _: Look, _: f32, _: f32, _: f32) {}
    fn line(&mut self, _: f32, _: f32, _: f32) {}
    fn frame(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn chest(&mut self, _: f32, _: f32, _: f32) {}
    fn shrink(&mut self, _: f32, _: f32) {}
}

#[cfg(test)]
mod tests;
