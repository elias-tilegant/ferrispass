//! The one way an icon stored in a vault becomes an image on the screen.
//!
//! A vault carries icons as bytes some other program wrote, and a shared
//! vault carries the ones someone else picked. They are foreign image data
//! that gets decoded on every open, so [`decode`] is narrow about what it
//! takes:
//!
//! 1. PNG and ICO, and nothing else. The other formats a KeePass client can
//!    store (JPEG, GIF, BMP, WebP, SVG) are not read at all.
//! 2. Of an ICO one picture is read ([`Picture::best_of_ico`]). It has to be
//!    a PNG, for which the rules of any PNG hold, or an uncompressed BMP of
//!    32 or 24 bits a pixel ([`Bitmap`]). One with a palette is not read.
//! 3. At most [`MAX_BYTES`] bytes, [`MAX_SIDE`] pixels on a side of the
//!    picture that is read, and [`MAX_PICTURES`] pictures in an ICO, each
//!    inside the data and clear of the others. [`Picture::find`] checks all
//!    of it, by the headers, before anything is decoded or allocated.
//! 4. The PNG decoder gets the chunks the picture is made of and no others
//!    ([`picture_only`]). A color profile, a text or an animation is packed
//!    data of its own, which can inflate to a thousand times its size. It
//!    gets no palette of a length it would panic on.
//! 5. The image that reaches the screen is written new, from the decoded
//!    pixels, no larger than [`KEPT_SIDE`]. The drawing code never gets the
//!    bytes of the vault.
//!
//! Anything else gives `None`, and the entry shows the glyph of its kind. So
//! does a picture without a visible pixel. What is wrong with the data is not
//! said anywhere: no log, no message.
//!
//! One icon is cheap then, but a vault can hold thousands, and packed they
//! take next to no room in the file. All icons of a vault together get
//! [`MAX_COST`]. One that no longer fits is not drawn; a cheaper one behind
//! it still can be.
//!
//! An icon is drawn smaller than it is or as large as it is, never larger
//! ([`FaviconImage::fitted`]), and it never stands in for an entry's title or
//! host, which is all that tells two entries apart: anyone who can write to
//! the vault can store the icon of a well-known site.
//!
//! The snapshot is built again after every change to the vault, on the main
//! thread. [`CustomIcons`] keeps what was decoded, so that costs a hash for
//! each icon and not a decode, however many entries share the icon. The many
//! icons that opening a vault or a merge can bring in are decoded in the
//! background, before the main thread gets the vault.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Image, ImageFormat};
use sha2::{Digest as _, Sha256};
use tiny_skia::{ColorU8, Pixmap, PremultipliedColorU8};
use uuid::Uuid;

use crate::domain::FaviconImage;
use crate::keepass::SaveAbortHandle;

/// The most bytes an icon may have. KeePassXC stores icons of 128 pixels,
/// which are far below this.
pub const MAX_BYTES: usize = 256 * 1024;

/// The most pixels an icon may have on a side.
pub const MAX_SIDE: u32 = 512;

/// The most pictures an ICO may have. Of 129 files looked at, most had one to
/// four and none more than ten.
const MAX_PICTURES: usize = 32;

/// What the icons of one vault may cost together, by [`cost`]. Icons of 128
/// pixels a side and 8 KB fit 1,300 times. The worst vault tried, made to be
/// slow, took 5.7 seconds to decode, and one second without the trick that
/// [`cost`] describes. Opening a vault and a merge decode in the background.
/// The main thread decodes only what a change in the vault itself brings in,
/// or makes room for by deleting other icons.
const MAX_COST: usize = 16 * 1024 * 1024;

/// The most bytes of icons that are hashed each time a snapshot is built,
/// which is after every change: about 0.15 seconds. Only a vault with
/// hundreds of large icons that are the same or past [`MAX_COST`] gets there,
/// or one with more than 100,000 icons.
const MAX_HASHED: usize = 64 * 1024 * 1024;

/// What every icon counts on top of its bytes in both budgets, however small
/// it is, so that there is an end to how many are looked at and kept. One of
/// a single pixel takes 4 microseconds to decode and keep, and one that is
/// refused by its headers half of one, each time it is looked at.
const EACH: usize = 512;

/// The longest side of the image that is kept, in pixels. Enough for 28
/// points on a Retina display, the size of a row in the main window.
const KEPT_SIDE: u32 = 64;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The image in `bytes`, or `None` when it is neither a PNG nor an ICO with a
/// picture this module reads, too large or broken.
pub fn decode(bytes: &[u8]) -> Option<FaviconImage> {
    Picture::find(bytes)?.decode()
}

/// The one picture that is read from the data of an icon: found and measured,
/// but not decoded. It borrows the data, so finding it allocates nothing.
struct Picture<'a> {
    /// The width and the height in pixels, within the limits.
    size: (u32, u32),
    data: Data<'a>,
}

enum Data<'a> {
    /// A PNG, from its signature on, with all that came with it.
    Png(&'a [u8]),
    Bitmap(Bitmap<'a>),
}

impl<'a> Picture<'a> {
    /// The picture in `bytes`, when the data and what its headers state are
    /// within the limits.
    fn find(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > MAX_BYTES {
            return None;
        }
        Self::png(bytes).or_else(|| Self::best_of_ico(bytes))
    }

    fn png(bytes: &'a [u8]) -> Option<Self> {
        Some(Self {
            size: stated_size(bytes)?,
            data: Data::Png(bytes),
        })
    }

    /// The best picture of the ICO in `bytes` for an image of [`KEPT_SIDE`]:
    /// the smallest that is at least as large, else the largest. If that one
    /// is not read there is no image, whatever the others are.
    fn best_of_ico(bytes: &'a [u8]) -> Option<Self> {
        // Two bytes of 0, the type (2 is a cursor), the number of pictures.
        // Then the directory, with 16 bytes for each.
        let [0, 0, 1, 0, count @ ..] = *bytes.first_chunk::<6>()? else {
            return None;
        };
        let count = usize::from(u16::from_le_bytes(count));
        if count > MAX_PICTURES {
            return None;
        }
        let pictures_start = 6 + count * 16;
        let (directory, _) = bytes.get(6..pictures_start)?.as_chunks();
        let entries = directory.iter().map(Entry::read);
        for (at, entry) in entries.clone().enumerate() {
            let inside = entry.start >= pictures_start as u64 && entry.end <= bytes.len() as u64;
            let mut others = entries.clone().skip(at + 1);
            if !inside || others.any(|other| entry.overlaps(&other)) {
                return None;
            }
        }
        // One size can be there several times, in fewer colors as well. A BMP
        // of any other number of bits is not read, so 0 goes before those: it
        // says nothing, and is common for a PNG.
        let best = entries.min_by_key(|entry| {
            let side = entry.longest_side();
            let too_small = side < KEPT_SIDE;
            let depth = match entry.bits {
                32 => 0,
                24 => 1,
                0 => 2,
                _ => 3,
            };
            (too_small, side.abs_diff(KEPT_SIDE), depth)
        })?;
        let data = &bytes[best.start as usize..best.end as usize];
        let picture = Self::png(data).or_else(|| Bitmap::find(data))?;
        best.is_for(picture.size).then_some(picture)
    }

    fn decode(&self) -> Option<FaviconImage> {
        #[cfg(test)]
        decodes::count();
        let pixels = match &self.data {
            Data::Png(bytes) => Pixmap::decode_png(&picture_only(bytes)?).ok()?,
            Data::Bitmap(bitmap) => bitmap.pixels(self.size)?,
        };
        // What the decoder made has to be what the header said.
        if (pixels.width(), pixels.height()) != self.size {
            return None;
        }
        let pixels = shrunk(pixels)?;
        if pixels.pixels().iter().all(|pixel| pixel.alpha() == 0) {
            return None;
        }
        let png = pixels.encode_png().ok()?;
        Some(FaviconImage::decoded(
            Arc::new(Image::from_bytes(ImageFormat::Png, png)),
            pixels.width(),
            pixels.height(),
        ))
    }
}

/// `width` and `height`, when a picture may be that large.
fn within_limits(width: u32, height: u32) -> Option<(u32, u32)> {
    let allowed = 1..=MAX_SIDE;
    (allowed.contains(&width) && allowed.contains(&height)).then_some((width, height))
}

/// The width and the height a PNG states in its header, read from the first
/// 24 bytes. `None` for anything that does not start like a PNG, and for a
/// size past the limits.
fn stated_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(&SIGNATURE)?;
    // The first chunk is IHDR, 13 bytes long, and starts with the two sides.
    let rest = rest.strip_prefix(&[0, 0, 0, 13, b'I', b'H', b'D', b'R'])?;
    let (width, rest) = rest.split_first_chunk()?;
    let height = rest.first_chunk()?;
    within_limits(u32::from_be_bytes(*width), u32::from_be_bytes(*height))
}

/// The chunks a still picture is made of: the header, the palette, the
/// transparent colors, the pixels and the end.
const PICTURE_CHUNKS: [&[u8; 4]; 5] = [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"];

/// The PNG in `bytes` with its [`PICTURE_CHUNKS`] alone, as they are, and
/// without what stands behind its end. `None` when a chunk runs out of the
/// data, the end is missing or a palette is not a list of 1 to 256 colors:
/// on such a palette the decoder panics, which would end the app. All else,
/// the checksums too, is the decoder's to check. It refuses a second header,
/// palette or list of transparent colors before it makes room for one, and
/// reads nothing behind the pixels.
fn picture_only(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(&SIGNATURE)?;
    let mut picture = SIGNATURE.to_vec();
    loop {
        // The length of the data, the name, the data, the checksum.
        let length = u32::from_be_bytes(*rest.first_chunk()?) as usize;
        let (chunk, behind) = rest.split_at_checked(length.checked_add(12)?)?;
        let name = &chunk[4..8];
        // Three bytes for each color.
        if name == b"PLTE" && !(matches!(length, 3..=768) && length.is_multiple_of(3)) {
            return None;
        }
        if PICTURE_CHUNKS.iter().any(|kept| kept[..] == *name) {
            picture.extend_from_slice(chunk);
        }
        if name == b"IEND" {
            return Some(picture);
        }
        rest = behind;
    }
}

/// What an ICO's directory says about one of its pictures.
struct Entry {
    /// 0 stands for 256 and for anything larger.
    width: u8,
    height: u8,
    /// The bits of a pixel. Some files leave it at 0.
    bits: u16,
    /// Where the data starts and ends in the file. The start and the length
    /// have 32 bits each, so their sum always fits.
    start: u64,
    end: u64,
}

impl Entry {
    fn read(line: &[u8; 16]) -> Self {
        let number = |at| u64::from(u32_at(line, at));
        Self {
            width: line[0],
            height: line[1],
            bits: u16::from_le_bytes([line[6], line[7]]),
            start: number(12),
            end: number(12) + number(8),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    fn longest_side(&self) -> u32 {
        let side = |stated: u8| if stated == 0 { 256 } else { stated.into() };
        side(self.width).max(side(self.height))
    }

    /// Whether a picture of this size is the one the entry promises. It was
    /// picked by the entry, so it has to be.
    fn is_for(&self, (width, height): (u32, u32)) -> bool {
        let fits = |side: u32, stated: u8| match stated {
            0 => side >= 256,
            _ => side == u32::from(stated),
        };
        fits(width, self.width) && fits(height, self.height)
    }
}

/// The number in the four bytes from `at` on, the lowest first.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// An uncompressed picture as an ICO holds it: a BMP without the header of a
/// file. The rows go from the bottom up, each filled up to 4 bytes.
struct Bitmap<'a> {
    /// The bytes of a pixel: blue, green and red, and with 4 the alpha.
    depth: usize,
    colors: &'a [u8],
    /// A bit for each pixel, set where the picture is transparent. Some
    /// files with an alpha leave it out.
    mask: Option<&'a [u8]>,
}

impl<'a> Bitmap<'a> {
    /// The picture in `data`, when its header is within the limits and all
    /// of its colors are there.
    fn find(data: &'a [u8]) -> Option<Picture<'a>> {
        let (header, rows) = data.split_at_checked(40)?;
        // The length of the header, one plane with the bits of a pixel, no
        // compression, no palette.
        let number = |at| u32_at(header, at);
        let depth = match (number(0), number(12), number(16), number(32)) {
            (40, 0x0018_0001, 0, 0) => 3,
            (40, 0x0020_0001, 0, 0) => 4,
            _ => return None,
        };
        // The height counts twice, for the colors and for the mask. One below
        // zero, which means rows from the top down, reads as a huge one.
        let (width, heights) = (number(4), number(8));
        if heights % 2 != 0 {
            return None;
        }
        // Nothing is multiplied with a side before it is checked.
        let size = within_limits(width, heights / 2)?;
        let height = size.1 as usize;
        let (colors, behind) = rows.split_at_checked(row(width, 8 * depth) * height)?;
        let bitmap = Self {
            depth,
            colors,
            mask: behind.get(..row(width, 1) * height),
        };
        Some(Picture {
            size,
            data: Data::Bitmap(bitmap),
        })
    }

    /// The pixels, for the size that was found with them.
    ///
    /// When a pixel has an alpha, the alphas say what shows, and the mask is
    /// not looked at: many files leave it empty. When none has, the program
    /// that wrote the file knew of no alpha, as with 3 bytes a pixel, and the
    /// mask says it. Without a mask nothing does, and there is no picture.
    fn pixels(&self, (width, height): (u32, u32)) -> Option<Pixmap> {
        let (with_alpha, _) = self.colors.as_chunks::<4>();
        let has_alpha = self.depth == 4 && with_alpha.iter().any(|pixel| pixel[3] != 0);
        let mask = if has_alpha { None } else { Some(self.mask?) };
        let alpha = |x: usize, y: usize, color: &[u8]| match mask {
            None => color[3],
            Some(mask) if mask[y * row(width, 1) + x / 8] & (0x80 >> (x % 8)) != 0 => 0,
            Some(_) => 255,
        };
        let mut pixels = Pixmap::new(width, height)?;
        let from_below = pixels.pixels_mut().chunks_exact_mut(width as usize).rev();
        let rows = self.colors.chunks_exact(row(width, 8 * self.depth));
        for (y, (line, colors)) in from_below.zip(rows).enumerate() {
            let colors = colors.chunks_exact(self.depth);
            for (x, (pixel, color)) in line.iter_mut().zip(colors).enumerate() {
                let alpha = alpha(x, y, color);
                *pixel = ColorU8::from_rgba(color[2], color[1], color[0], alpha).premultiply();
            }
        }
        // Zeros for every pixel are an empty picture, not a black square. What
        // the rows are filled up with does not count, whatever it is.
        let black = ColorU8::from_rgba(0, 0, 0, 255).premultiply();
        if mask.is_some() && pixels.pixels().iter().all(|pixel| *pixel == black) {
            return None;
        }
        Some(pixels)
    }
}

/// The bytes of a row of `width` pixels with `bits` each.
fn row(width: u32, bits: usize) -> usize {
    (width as usize * bits).div_ceil(32) * 4
}

/// What an icon of `length` bytes costs at most to decode: [`EACH`], one for
/// each byte and one for every 4 pixels. In a release build on an M3 Pro, 4
/// pixels take up to 90 ns, in a PNG that is interlaced, filtered and has a
/// transparent color. A byte takes up to 50 ns when it is packed as tightly as
/// possible. It takes up to 330 ns in data no encoder has a reason to write:
/// thousands of empty blocks, each with a table of codes that has to be set
/// up. An ICO counts with all of its bytes and the pixels of the one picture
/// that is read; one that is not packed takes less.
fn cost(length: usize, (width, height): (u32, u32)) -> usize {
    EACH + length + (width as usize * height as usize).div_ceil(4)
}

/// `pixels` with a longest side of at most [`KEPT_SIDE`], in the same
/// proportions. Each new pixel is the average of the area it covers, so a
/// large icon does not lose its thin lines. The colors are premultiplied, so
/// transparent pixels do not bleed into the edge.
fn shrunk(pixels: Pixmap) -> Option<Pixmap> {
    let (width, height) = (pixels.width(), pixels.height());
    let longest = width.max(height);
    if longest <= KEPT_SIDE {
        return Some(pixels);
    }
    let scaled = |side: u32| (side * KEPT_SIDE).div_ceil(longest).max(1);
    let (new_width, new_height) = (scaled(width), scaled(height));
    let columns = shares(width, new_width);
    let rows = shares(height, new_height);
    let from = pixels.pixels();
    let mut small = Pixmap::new(new_width, new_height)?;
    let into = small.pixels_mut();
    for (y, row) in rows.iter().enumerate() {
        for (x, column) in columns.iter().enumerate() {
            let (mut sum, mut area) = ([0_f32; 4], 0_f32);
            for &(from_y, share_y) in row {
                for &(from_x, share_x) in column {
                    let pixel = from[(from_y * width + from_x) as usize];
                    let share = share_x * share_y;
                    let parts = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
                    for (sum, part) in sum.iter_mut().zip(parts) {
                        *sum += f32::from(part) * share;
                    }
                    area += share;
                }
            }
            let [red, green, blue, alpha] = sum.map(|part| (part / area).round() as u8);
            // Rounding can put a color one step above its alpha.
            into[y * new_width as usize + x] = PremultipliedColorU8::from_rgba(
                red.min(alpha),
                green.min(alpha),
                blue.min(alpha),
                alpha,
            )?;
        }
    }
    Some(small)
}

/// For each of `to` pixels, the pixels of a side of `from` that it covers,
/// each with the share it covers of it.
fn shares(from: u32, to: u32) -> Vec<Vec<(u32, f32)>> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|at| {
            let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
            (start.floor() as u32..(end.ceil() as u32).min(from))
                .map(|pixel| {
                    let covered = end.min((pixel + 1) as f32) - start.max(pixel as f32);
                    (pixel, covered.max(0.))
                })
                .collect()
        })
        .collect()
}

/// The icons that have been looked at, by the hash of their bytes.
type Decoded = HashMap<[u8; 32], Known>;

#[derive(Clone)]
enum Known {
    /// `None` for data that [`decode`] refused, so it is not tried again on
    /// every change.
    Decoded(Option<FaviconImage>),
    /// It came up where nothing may be decoded, and shows as none. The next
    /// [`CustomIcons::catching_up`] is for it.
    NotYet,
}

impl Known {
    fn image(&self) -> Option<FaviconImage> {
        match self {
            Self::Decoded(image) => image.clone(),
            Self::NotYet => None,
        }
    }
}

/// The decoded icons of one open vault. It belongs to the vault's document
/// and goes away with it when the vault locks. A merge that is being saved
/// has a copy, which goes away with the merge.
#[derive(Clone)]
pub(crate) struct CustomIcons {
    decoded: Decoded,
    /// The icons of the snapshot before, while a new one is built.
    before: Decoded,
    /// What was found for each icon of the vault, by its id, while a snapshot
    /// is built. Many entries can share an icon, which is hashed once.
    found: HashMap<Uuid, Option<FaviconImage>>,
    /// What the icons of the snapshot that is built can still cost. An icon
    /// that was decoded before counts as well, so the same icons show after
    /// a change as when the vault was opened.
    left: usize,
    budget: usize,
    /// How many more bytes the snapshot that is built may hash, with [`EACH`]
    /// for every icon it looks at.
    to_hash: usize,
    /// The save the snapshot is built for, when that can be aborted. Once it
    /// is, no further icon is looked at.
    abort: Option<SaveAbortHandle>,
    /// Whether an icon that is not known yet stays so.
    only_known: bool,
}

impl Default for CustomIcons {
    fn default() -> Self {
        Self::with_budget(MAX_COST)
    }
}

impl CustomIcons {
    fn with_budget(budget: usize) -> Self {
        Self {
            decoded: Decoded::new(),
            before: Decoded::new(),
            found: HashMap::new(),
            left: budget,
            budget,
            to_hash: MAX_HASHED,
            abort: None,
            only_known: false,
        }
    }

    /// With what `other` knows as well: a merge has its icons from two sides.
    pub(crate) fn and(mut self, other: &Self) -> Self {
        for (key, known) in &other.decoded {
            match self.decoded.get(key) {
                Some(Known::Decoded(_)) => {}
                Some(Known::NotYet) | None => {
                    self.decoded.insert(*key, known.clone());
                }
            }
        }
        self
    }

    /// Until the end of the next [`Self::rebuild`], decodes nothing: an icon
    /// that is not known shows as none. It stays that way through every later
    /// change of the vault, which happens on the main thread.
    pub(crate) fn only_known(mut self) -> Self {
        self.only_known = true;
        self
    }

    /// For the background: what was left undecoded is decoded with the next
    /// [`Self::rebuild`].
    pub(crate) fn catching_up(mut self) -> Self {
        self.decoded
            .retain(|_, known| !matches!(known, Known::NotYet));
        self
    }

    /// Until the end of the next [`Self::rebuild`], asks `abort` before each
    /// icon.
    pub(crate) fn asking(mut self, abort: &SaveAbortHandle) -> Self {
        self.abort = Some(abort.clone());
        self
    }

    /// Runs `build`, which takes every icon of a snapshot from
    /// [`Self::image`], and drops the icons it did not ask for.
    pub(crate) fn rebuild<R>(&mut self, build: impl FnOnce(&mut Self) -> R) -> R {
        self.before = std::mem::take(&mut self.decoded);
        self.left = self.budget;
        self.to_hash = MAX_HASHED;
        let built = build(self);
        self.before = Decoded::new();
        self.found = HashMap::new();
        self.abort = None;
        self.only_known = false;
        built
    }

    /// The image of the icon the vault has under `id`, whose data is `bytes`.
    pub(crate) fn image(&mut self, id: Uuid, bytes: &[u8]) -> Option<FaviconImage> {
        if let Some(found) = self.found.get(&id) {
            return found.clone();
        }
        let image = self.look_up(bytes);
        self.found.insert(id, image.clone());
        image
    }

    fn look_up(&mut self, bytes: &[u8]) -> Option<FaviconImage> {
        if self.abort.as_ref().is_some_and(|abort| abort.is_aborted()) {
            return None;
        }
        // Counted before anything is looked at: an icon that is refused by
        // its headers is not kept, so it is looked at after every change.
        self.to_hash = self.to_hash.checked_sub(EACH)?;
        let picture = Picture::find(bytes)?;
        self.to_hash = self.to_hash.checked_sub(bytes.len())?;
        let key: [u8; 32] = Sha256::digest(bytes).into();
        if let Some(known) = self.decoded.get(&key) {
            return known.image();
        }
        self.left = self.left.checked_sub(cost(bytes.len(), picture.size))?;
        let known = match self.before.remove(&key) {
            Some(known) => known,
            None if self.only_known => Known::NotYet,
            None => Known::Decoded(picture.decode()),
        };
        let image = known.image();
        self.decoded.insert(key, known);
        image
    }
}

/// How many icons were decoded on the main thread and how many in the
/// background, for tests of the app. Both are the same thread there, so the
/// test's scheduler is asked which of the two it is running.
#[cfg(test)]
pub(crate) mod decodes {
    use std::cell::RefCell;

    use gpui::BackgroundExecutor;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Decodes {
        pub(crate) on_main: usize,
        pub(crate) in_background: usize,
    }

    struct Watch {
        executor: BackgroundExecutor,
        each: Box<dyn Fn()>,
        seen: Decodes,
    }

    thread_local! {
        static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
    }

    /// Counts from here on, for the test that runs on `executor`.
    pub(crate) fn watch(executor: BackgroundExecutor) {
        watch_each(executor, || ());
    }

    /// The same, and calls `each` before every icon that is decoded.
    pub(crate) fn watch_each(executor: BackgroundExecutor, each: impl Fn() + 'static) {
        WATCH.set(Some(Watch {
            executor,
            each: Box::new(each),
            seen: Decodes::default(),
        }));
    }

    /// The icons decoded since [`watch`], after which nothing is counted.
    pub(crate) fn take() -> Decodes {
        WATCH.take().expect("a test that watches").seen
    }

    pub(super) fn count() {
        WATCH.with_borrow_mut(|watch| {
            let Some(watch) = watch else {
                return;
            };
            (watch.each)();
            if watch.executor.is_main_thread() {
                watch.seen.on_main += 1;
            } else {
                watch.seen.in_background += 1;
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use gpui::{point, px, size};
    use keepass::Database;

    use super::*;
    use crate::domain::{VaultGroup, VaultSnapshot};
    use crate::keepass::{DecodedDatabase, VaultDocument};

    /// A PNG of `width` by `height` pixels in one color.
    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        painted(width, height, |_, _| COPPER)
    }

    /// An uncompressed picture as an ICO holds it, with a mask that is set
    /// where `hidden` says so. With 24 `bits` the alpha is left out.
    fn bitmap(
        (width, height): (u32, u32),
        bits: usize,
        color: impl Fn(u32, u32) -> [u8; 4],
        hidden: impl Fn(u32, u32) -> bool,
    ) -> Vec<u8> {
        let mut data = Vec::new();
        let plane_and_bits = 1 | (bits as u32) << 16;
        for number in [40, width, height * 2, plane_and_bits, 0, 0, 0, 0, 0, 0] {
            data.extend_from_slice(&number.to_le_bytes());
        }
        for y in (0..height).rev() {
            for x in 0..width {
                let [red, green, blue, alpha] = color(x, y);
                data.extend_from_slice(&[blue, green, red, alpha][..bits / 8]);
            }
            data.resize(data.len().next_multiple_of(4), 0);
        }
        for y in (0..height).rev() {
            let at = data.len();
            data.resize(at + width.div_ceil(32) as usize * 4, 0);
            for x in (0..width).filter(|x| hidden(*x, y)) {
                data[at + x as usize / 8] |= 0x80 >> (x % 8);
            }
        }
        data
    }

    /// An ICO with `pictures`, each with the side and the bits its line in
    /// the directory states.
    fn ico(pictures: &[(u32, u16, Vec<u8>)]) -> Vec<u8> {
        let mut file = vec![0, 0, 1, 0, pictures.len() as u8, 0];
        let mut start = 6 + 16 * pictures.len();
        for (side, bits, data) in pictures {
            // 256 comes out as 0, which is how the format writes it.
            file.extend_from_slice(&[*side as u8, *side as u8, 0, 0, 1, 0]);
            file.extend_from_slice(&bits.to_le_bytes());
            file.extend_from_slice(&(data.len() as u32).to_le_bytes());
            file.extend_from_slice(&(start as u32).to_le_bytes());
            start += data.len();
        }
        for (_, _, data) in pictures {
            file.extend_from_slice(data);
        }
        file
    }

    const COPPER: [u8; 4] = [0xC7, 0x4A, 0x1B, 0xFF];

    /// An ICO with one uncompressed picture in one color.
    pub(crate) fn plain_ico(side: u32) -> Vec<u8> {
        let picture = bitmap((side, side), 32, |_, _| COPPER, |_, _| false);
        ico(&[(side, 32, picture)])
    }

    fn painted(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut pixels = Pixmap::new(width, height).expect("a picture");
        for (at, pixel) in pixels.pixels_mut().iter_mut().enumerate() {
            let at = at as u32;
            let [red, green, blue, alpha] = color(at % width, at / width);
            *pixel = PremultipliedColorU8::from_rgba(red, green, blue, alpha).expect("a color");
        }
        pixels.encode_png().expect("a PNG")
    }

    /// `png` with another width and height in its header, and the checksum
    /// that goes with them.
    fn claiming(mut png: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let checksum = crc32(&png[12..29]).to_be_bytes();
        png[29..33].copy_from_slice(&checksum);
        png
    }

    /// A PNG of one color whose data is padded to `length` bytes by a chunk
    /// every decoder skips.
    fn padded(length: usize) -> Vec<u8> {
        let png = png(32, 32);
        let filler = vec![b'a'; length - png.len() - 12];
        let padded = with_chunk(&png, b"prVt", &filler);
        assert_eq!(padded.len(), length);
        padded
    }

    /// `png` with one more chunk right after its header, with a checksum
    /// that is right.
    fn with_chunk(png: &[u8], name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        // The signature is 8 bytes, the header 25.
        let (head, rest) = png.split_at(33);
        let named = [&name[..], data].concat();
        let length = (data.len() as u32).to_be_bytes();
        let checksum = crc32(&named).to_be_bytes();
        [head, &length, &named, &checksum, rest].concat()
    }

    /// The name and the data of a chunk of a PNG.
    type Chunk = (&'static [u8; 4], Vec<u8>);

    /// A PNG of `side` by `side` pixels made of `chunks` between its header
    /// and its end, with checksums that are right. `kind` is how the header
    /// says that a pixel is stored: 3 for the number of a color, 6 for the
    /// color and its alpha, 8 bits for each part.
    fn assembled(side: u32, kind: u8, chunks: &[Chunk]) -> Vec<u8> {
        let sides = [side.to_be_bytes(), side.to_be_bytes()].concat();
        let header = [&sides[..], &[8, kind, 0, 0, 0]].concat();
        let header: Chunk = (b"IHDR", header);
        let mut png = SIGNATURE.to_vec();
        for (name, data) in [&header].into_iter().chain(chunks) {
            let named = [&name[..], data].concat();
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            png.extend_from_slice(&named);
            png.extend_from_slice(&crc32(&named).to_be_bytes());
        }
        png.extend_from_slice(b"\0\0\0\0IEND\xAE\x42\x60\x82");
        png
    }

    /// `rows` as the pixels of a PNG hold them, in one block that is not
    /// packed.
    fn stored(rows: &[u8]) -> Vec<u8> {
        let length = rows.len() as u16;
        let (low, high) = rows.iter().fold((1, 0), |(low, high), byte| {
            let low = (low + u32::from(*byte)) % 65_521;
            (low, (high + low) % 65_521)
        });
        let mut data = vec![0x78, 0x01, 1];
        data.extend_from_slice(&length.to_le_bytes());
        data.extend_from_slice(&(!length).to_le_bytes());
        data.extend_from_slice(rows);
        data.extend_from_slice(&(high << 16 | low).to_be_bytes());
        data
    }

    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }

    fn pixels_of(image: &FaviconImage) -> Pixmap {
        Pixmap::decode_png(image.image().bytes()).expect("a PNG of our own")
    }

    #[test]
    fn a_png_is_decoded_and_kept_small() {
        for (from, kept) in [
            ((16, 16), (16, 16)),
            ((32, 32), (32, 32)),
            ((64, 64), (64, 64)),
            ((128, 128), (64, 64)),
            ((180, 180), (64, 64)),
            ((MAX_SIDE, MAX_SIDE), (64, 64)),
            ((128, 32), (64, 16)),
            ((3, 400), (1, 64)),
        ] {
            // What stands behind the picture is no part of it.
            let mut bytes = png(from.0, from.1);
            bytes.extend_from_slice(b"left behind");
            let image = decode(&bytes).unwrap_or_else(|| panic!("{from:?} is refused"));
            assert_eq!(image.pixels(), kept, "{from:?}");
            assert_eq!(image.image().format(), ImageFormat::Png);
            assert!(
                !image.image().bytes().ends_with(b"left behind"),
                "the bytes of the vault go nowhere, {from:?}"
            );
            let pixel = pixels_of(&image).pixels()[0].demultiply();
            assert_eq!(
                (pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()),
                (0xC7, 0x4A, 0x1B, 0xFF),
                "the color stays, {from:?}"
            );
        }
    }

    /// The average of a checkerboard of black and nothing is black at half
    /// the strength, not a gray.
    #[test]
    fn shrinking_averages_and_keeps_the_edge_clean() {
        let bytes = painted(128, 128, |x, y| {
            [0, 0, 0, if (x + y) % 2 == 0 { 255 } else { 0 }]
        });
        let image = decode(&bytes).expect("an icon");
        for pixel in pixels_of(&image).pixels() {
            assert_eq!((pixel.red(), pixel.green(), pixel.blue()), (0, 0, 0));
            assert!((127..=128).contains(&pixel.alpha()), "{}", pixel.alpha());
        }
    }

    #[test]
    fn other_formats_are_not_read() {
        // A cursor is an ICO but for its type.
        let mut cursor = plain_ico(32);
        assert!(decode(&cursor).is_some());
        cursor[2] = 2;
        let others: [(&str, Vec<u8>); 8] = [
            ("nothing", Vec::new()),
            ("JPEG", [&[0xFF, 0xD8, 0xFF, 0xE0][..], &[0; 64]].concat()),
            (
                "GIF",
                [&b"GIF89a"[..], &[1, 0, 1, 0, 0, 0, 0, 0x3B]].concat(),
            ),
            (
                "WebP",
                b"RIFF\x1A\0\0\0WEBPVP8L\x0D\0\0\0\x2F\0\0\0".to_vec(),
            ),
            ("BMP", [&b"BM"[..], &[0; 64]].concat()),
            ("cursor", cursor),
            (
                "SVG",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"/>".to_vec(),
            ),
            ("text", b"not a picture".to_vec()),
        ];
        for (name, bytes) in others {
            assert!(decode(&bytes).is_none(), "{name}");
        }
    }

    #[test]
    fn a_broken_png_is_refused() {
        let good = png(32, 32);
        assert!(decode(&good).is_some());
        // Cut off anywhere, down to nothing.
        for length in 0..good.len() - 12 {
            assert!(decode(&good[..length]).is_none(), "cut at {length}");
        }
        // Any byte of the header or of the pixels turned around.
        for at in 0..good.len() - 16 {
            let mut broken = good.clone();
            broken[at] ^= 0xFF;
            // A chunk can turn into one a decoder skips; then the picture
            // has no pixels, and that is refused too.
            assert!(decode(&broken).is_none(), "byte {at}");
        }
    }

    /// Both limits are read off the data before a pixel is decoded: the
    /// header may claim any size, and the check has to stop there. The data
    /// behind these headers is good or missing, so without the check the
    /// answer would come from the decoder, or not at all for a size it
    /// cannot hold.
    #[test]
    fn an_oversized_icon_is_refused_before_it_is_decoded() {
        assert!(decode(&png(MAX_SIDE, 1)).is_some());
        for (width, height) in [(MAX_SIDE + 1, 1), (1, MAX_SIDE + 1), (600, 600)] {
            assert!(decode(&png(width, height)).is_none(), "{width}x{height}");
        }
        for (width, height) in [(0, 32), (32, 0), (60_000, 60_000), (u32::MAX, u32::MAX)] {
            let bytes = claiming(png(8, 8), width, height);
            assert!(Picture::find(&bytes).is_none(), "{width}x{height}");
            assert!(decode(&bytes).is_none(), "claims {width}x{height}");
        }
        assert!(decode(&padded(MAX_BYTES)).is_some(), "as large as allowed");
        assert!(decode(&padded(MAX_BYTES + 1)).is_none(), "one byte more");
    }

    /// A PNG can carry more than its picture: a color profile that inflates
    /// to many times its size, animation frames, texts. The decoder gets none
    /// of it. It refuses a picture whose animation chunk is broken, so the
    /// icon here only shows because the chunk never reaches it.
    #[test]
    fn only_the_picture_reaches_the_decoder() {
        let good = png(32, 32);
        assert_eq!(picture_only(&good).as_ref(), Some(&good), "all of it");
        // What packs 4 MB of nothing into a few KB, as the profile of a
        // display: the pixels of a large empty picture, without its name.
        let empty = Pixmap::new(1024, 1024).expect("a picture").encode_png();
        let empty = empty.expect("a PNG");
        let at = empty.windows(4).position(|name| name == b"IDAT");
        let packed = &empty[at.expect("pixels") + 4..empty.len() - 16];
        let profile = [b"display\0\0", packed].concat();
        let mut extras = good.clone();
        for (name, data) in [
            (b"iCCP", &profile[..]),
            (b"zTXt", &profile),
            (b"eXIf", b"a camera"),
            (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
        ] {
            extras = with_chunk(&extras, name, data);
        }
        extras.extend_from_slice(b"left behind");
        assert_eq!(picture_only(&extras).as_ref(), Some(&good));
        assert_eq!(decode(&extras), decode(&good));

        let broken_animation = with_chunk(&good, b"fcTL", &[0xFF; 26]);
        assert!(Pixmap::decode_png(&broken_animation).is_err());
        assert!(decode(&broken_animation).is_some());
    }

    /// The decoder panics on a list of colors that ends in the middle of one
    /// or has more than 256, and a panic ends the app: a vault with such an
    /// icon could never be opened. The checksums of these files are right.
    #[test]
    fn a_png_with_a_broken_list_of_colors_is_refused() {
        // Three pixels of the first color, for each of the three rows.
        let pixels = stored(&[0; 12]);
        for length in (0..=12).chain(760..=780).chain([1024, 3 * 1024]) {
            let png = assembled(
                3,
                3,
                &[(b"PLTE", vec![90; length]), (b"IDAT", pixels.clone())],
            );
            let good = length % 3 == 0 && (1..=256).contains(&(length / 3));
            assert_eq!(decode(&png).is_some(), good, "{length} bytes");
            let ico = ico(&[(3, 8, png)]);
            assert_eq!(decode(&ico).is_some(), good, "{length} bytes, in an ICO");
        }
    }

    /// What the header, the colors and the transparent colors say counts once.
    /// The decoder refuses a second one before it acts on it, takes a list of
    /// transparent colors of any length, and does not get to what stands
    /// behind the pixels.
    #[test]
    fn a_chunk_that_is_there_twice_does_no_harm() {
        let huge = [&60_000_u32.to_be_bytes().repeat(2)[..], &[16, 6, 0, 0, 1]].concat();
        let colors = |count: usize| (b"PLTE", vec![90; 3 * count]);
        let clear = |length: usize| (b"tRNS", vec![200; length]);
        let pixels = (b"IDAT", stored(&[0; 12]));
        let good = [colors(256), clear(256), pixels.clone()];
        let shows = |chunks: &[Chunk]| {
            let png = assembled(3, 3, chunks);
            let image = decode(&png);
            assert_eq!(image, decode(&ico(&[(3, 8, png)])));
            image.is_some()
        };
        assert!(shows(&good));
        let header: Chunk = (b"IHDR", huge);
        for twin in [header, colors(256), colors(1), clear(256), clear(1)] {
            for at in 0..=good.len() {
                let mut chunks = good.to_vec();
                chunks.insert(at, twin.clone());
                let read = at < good.len();
                assert_eq!(shows(&chunks), !read, "{:?} at {at}", twin.0);
            }
        }
        for length in [0, 1, 255, 257, 100_000] {
            assert!(shows(&[colors(256), clear(length), pixels.clone()]));
            assert!(shows(&[colors(1), clear(length), pixels.clone()]));
        }
        assert!(!shows(&[clear(1), colors(1), pixels.clone()]));
        // An end with data in it is an end.
        assert!(shows(&[colors(1), pixels, (b"IEND", vec![1; 1_000])]));
    }

    /// Both kinds of picture an ICO can hold come out as they were painted,
    /// the right way up. The PNG in one is the PNG it would be alone.
    #[test]
    fn an_ico_is_decoded_and_kept_small() {
        // Every pixel has another color, and some of them no full alpha.
        let color = |x: u32, y: u32| {
            let alpha = if x < y { 255 } else { 128 };
            [x as u8, y as u8, 7, alpha]
        };
        let seen = |image: &FaviconImage, x: u32, y: u32| {
            let pixels = pixels_of(image);
            let pixel = pixels.pixel(x, y).expect("a pixel").demultiply();
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        };
        for side in [16, 18, 32, 48, 64] {
            let picture = bitmap((side, side), 32, color, |_, _| false);
            let mut bytes = ico(&[(side, 32, picture)]);
            bytes.extend_from_slice(b"left behind");
            let image = decode(&bytes).unwrap_or_else(|| panic!("{side} is refused"));
            assert_eq!(image.pixels(), (side, side));
            assert_eq!(image.image().format(), ImageFormat::Png);
            assert!(image.image().bytes().starts_with(&SIGNATURE), "a new PNG");
            assert_eq!(seen(&image, 2, side - 1), color(2, side - 1), "{side}");
            let [red, green, _, alpha] = seen(&image, side - 1, 2);
            // At half the strength a color loses its last bit.
            assert!(red.abs_diff(side as u8 - 1) <= 1 && green.abs_diff(2) <= 1);
            assert_eq!(alpha, 128, "{side}");
        }
        let wide = bitmap((128, 32), 32, |_, _| COPPER, |_, _| false);
        let mut wide = ico(&[(128, 32, wide)]);
        wide[7] = 32;
        let wide = decode(&wide).expect("a wide icon");
        assert_eq!((wide.pixels(), seen(&wide, 0, 0)), ((64, 16), COPPER));

        for side in [32, 256, MAX_SIDE] {
            let picture = painted(side, side, |x, _| [0, 0, 0, (x / 16 * 7 + 1) as u8]);
            let image = decode(&ico(&[(side, 32, picture.clone())]));
            assert!(image.is_some(), "a PNG of {side}");
            assert_eq!(image, decode(&picture));
        }
    }

    /// The smallest picture of at least 64 pixels, else the largest, and at
    /// one size the one with the most colors that can be read as a BMP. The
    /// directory decides, and when that picture is broken none of the others
    /// stands in.
    #[test]
    fn the_best_picture_of_an_ico_is_read_and_no_other() {
        // The picture that is read says which one it is by its color.
        let holding = |sides: &[(u32, u16)], broken: Option<usize>| {
            let pictures = sides.iter().enumerate().map(|(at, &(side, bits))| {
                let mut picture = painted(side, side, |_, _| [at as u8, 0, 0, 255]);
                if broken == Some(at) {
                    picture[0] = 0;
                }
                (side, bits, picture)
            });
            let image = decode(&ico(&pictures.collect::<Vec<_>>()))?;
            Some(usize::from(pixels_of(&image).pixels()[0].red()))
        };
        for (sides, best) in [
            (&[(16, 32), (32, 32), (48, 32)][..], 2),
            (&[(48, 32), (32, 32), (16, 32)], 0),
            (&[(16, 32), (64, 32), (256, 32)], 1),
            (&[(256, 32), (128, 32), (72, 32), (63, 32)], 2),
            (&[(256, 32), (48, 32)], 0),
            (&[(32, 1), (32, 32), (32, 8)], 1),
            (&[(32, 24), (32, 32)], 1),
            (&[(32, 0), (32, 24)], 1),
            (&[(32, 8), (32, 16), (32, 0), (32, 48)], 2),
            (&[(32, 32), (32, 32)], 0),
        ] {
            assert_eq!(holding(sides, None), Some(best), "{sides:?}");
            assert_eq!(holding(sides, Some(best)), None, "{sides:?}, broken");
            for other in (0..sides.len()).filter(|other| *other != best) {
                assert_eq!(holding(sides, Some(other)), Some(best), "{sides:?}");
            }
        }
        // A PNG whose bits the directory leaves out, next to a BMP with a
        // palette, which is not read.
        let few_colors = bitmap((32, 32), 8, |_, _| COPPER, |_, _| false);
        assert!(decode(&ico(&[(32, 8, few_colors.clone())])).is_none());
        let both = ico(&[(32, 8, few_colors), (32, 0, png(32, 32))]);
        assert_eq!(decode(&both), decode(&png(32, 32)));
    }

    /// The PNG in an ICO has no way around what holds for any PNG.
    #[test]
    fn a_png_in_an_ico_has_the_limits_of_any_png() {
        let holds = |side, png: &[u8]| ico(&[(side, 32, png.to_vec())]);
        let good = png(32, 32);
        assert!(decode(&holds(32, &good)).is_some());
        // A PNG whose size the directory can't tell from 256.
        for side in [600, 768] {
            assert!(Picture::find(&holds(256, &png(side, side))).is_none());
        }
        let claims = claiming(png(8, 8), u32::MAX, u32::MAX);
        assert!(Picture::find(&holds(256, &claims)).is_none());

        let broken_animation = with_chunk(&good, b"fcTL", &[0xFF; 26]);
        assert!(Pixmap::decode_png(&broken_animation).is_err());
        assert_eq!(decode(&holds(32, &broken_animation)), decode(&good));

        let mut no_checksum = good.clone();
        no_checksum[30] ^= 0xFF;
        assert!(decode(&holds(32, &no_checksum)).is_none());
        let empty = painted(32, 32, |_, _| [0; 4]);
        assert!(decode(&holds(32, &empty)).is_none());
    }

    /// What is no PNG in an ICO is one kind of BMP, with nothing in its header
    /// that would have to be understood. Each of these is refused by its
    /// header: the rows behind it are as long as in the good one or longer.
    #[test]
    fn an_ico_holds_plain_pictures_only() {
        let good = plain_ico(32);
        assert!(decode(&good).is_some());
        // Where the header of the picture starts.
        let changed = |at: usize, number: u32| {
            let mut bytes = good.clone();
            bytes[22 + at..26 + at].copy_from_slice(&number.to_le_bytes());
            bytes.resize(bytes.len() + 512, 1);
            Picture::find(&bytes).is_some()
        };
        assert!(changed(20, 12_345), "the length it states is not used");
        for (name, at, number) in [
            ("the header of an old BMP", 0, 12),
            ("the header of a newer BMP", 0, 124),
            ("rows from the top down", 8, 64_u32.wrapping_neg()),
            ("a height that is not doubled", 8, 32),
            ("an odd height", 8, 65),
            ("no plane", 12, 0x0020_0000),
            ("two planes", 12, 0x0020_0002),
            ("1 bit a pixel", 12, 0x0001_0001),
            ("4 bits a pixel", 12, 0x0004_0001),
            ("8 bits a pixel", 12, 0x0008_0001),
            ("16 bits a pixel", 12, 0x0010_0001),
            ("run lengths", 16, 1),
            ("bit fields", 16, 3),
            ("a JPEG", 16, 4),
            ("a table of colors", 32, 256),
        ] {
            assert!(!changed(at, number), "{name}");
        }
        // A whole BMP file, with the header of a file in front.
        let file = [&b"BM"[..], &[0; 12], &good[22..]].concat();
        assert!(decode(&ico(&[(32, 32, file)])).is_none());
    }

    /// The sides a BMP states are checked before anything is multiplied with
    /// them, and its rows have to be there before there is room for pixels.
    /// All of it is seen without decoding.
    #[test]
    fn an_oversized_picture_in_an_ico_is_refused_before_it_is_decoded() {
        let claims = |width: u32, height: u32| {
            let mut picture = bitmap((8, 8), 32, |_, _| COPPER, |_, _| false);
            picture[4..8].copy_from_slice(&width.to_le_bytes());
            picture[8..12].copy_from_slice(&height.wrapping_mul(2).to_le_bytes());
            Picture::find(&ico(&[(256, 32, picture)])).is_some()
        };
        for (width, height) in [
            (256, 256),
            (MAX_SIDE, MAX_SIDE),
            (MAX_SIDE + 1, 0),
            (0, MAX_SIDE),
            (0, 0),
            (1 << 30, 1 << 30),
            (u32::MAX, u32::MAX / 2),
        ] {
            assert!(!claims(width, height), "{width}x{height}");
        }
        // Too wide by one, with all of its rows.
        for (width, taken) in [(MAX_SIDE, true), (MAX_SIDE + 1, false)] {
            let picture = bitmap((width, 32), 24, |_, _| COPPER, |_, _| false);
            let mut bytes = ico(&[(256, 24, picture)]);
            bytes[7] = 32;
            assert_eq!(Picture::find(&bytes).is_some(), taken, "{width}");
        }
        let mut large = plain_ico(32);
        large.resize(MAX_BYTES, 0);
        assert!(decode(&large).is_some(), "as large as allowed");
        large.push(0);
        assert!(Picture::find(&large).is_none(), "one byte more");
    }

    /// Every line of the directory has to make sense, also the ones whose
    /// picture is not read.
    #[test]
    fn a_directory_that_lies_is_refused() {
        let picture = |side| bitmap((side, side), 32, |_, _| COPPER, |_, _| false);
        let good = ico(&[(48, 32, picture(48)), (16, 32, picture(16))]);
        let (length, end) = (picture(16).len() as u32, good.len() as u32);
        let start = end - length;
        // The length and the start in the line of the small picture.
        let states = |length: u32, start: u32| {
            let mut bytes = good.clone();
            bytes[30..34].copy_from_slice(&length.to_le_bytes());
            bytes[34..38].copy_from_slice(&start.to_le_bytes());
            Picture::find(&bytes).is_some()
        };
        assert!(states(length, start));
        for (name, length, start) in [
            ("one byte past the end", length + 1, start),
            ("behind the end", 1, end),
            ("a length past any end", u32::MAX, start),
            ("a start past any end", length, u32::MAX),
            ("a sum past 32 bits", u32::MAX, u32::MAX),
            ("a sum that wraps to the end", end + 11, u32::MAX - 10),
            ("in the header", 1, 5),
            ("in the directory", length, 37),
            ("on the last byte of the other", length, start - 1),
            ("the other picture", 40, 38),
            ("inside the other", 40, 100),
        ] {
            assert!(!states(length, start), "{name}");
        }

        // The picture has to be the one the directory promised.
        for (at, side) in [(6, 47), (7, 49), (6, 0)] {
            let mut bytes = good.clone();
            bytes[at] = side;
            assert!(Picture::find(&bytes).is_none(), "{side} at {at}");
        }

        let many = |count| ico(&vec![(16, 32, picture(16)); count]);
        assert!(decode(&many(MAX_PICTURES)).is_some());
        assert!(Picture::find(&many(MAX_PICTURES + 1)).is_none());
        assert!(Picture::find(&many(0)).is_none());
        let mut more_than_there_are = plain_ico(16);
        more_than_there_are[5] = 0xFF;
        assert!(Picture::find(&more_than_there_are).is_none());
    }

    /// A picture of 24 bits has no alpha, and one of 32 bits can come from a
    /// program that left it at 0 everywhere. Then the mask says what shows.
    /// When a single pixel has an alpha the mask counts for nothing.
    #[test]
    fn the_mask_stands_in_for_an_alpha_that_is_missing() {
        // Wider than the 32 bits a row of the mask is filled up to.
        let size = (33, 33);
        let shows =
            |bits, color: &dyn Fn(u32, u32) -> [u8; 4], hidden: &dyn Fn(u32, u32) -> bool| {
                decode(&ico(&[(
                    33,
                    bits,
                    bitmap(size, bits.into(), color, hidden),
                )]))
            };
        let corner = |x: u32, y: u32| x + y < 20 || x == 32;
        let as_painted = decode(&painted(
            33,
            33,
            |x, y| {
                if corner(x, y) { [0; 4] } else { COPPER }
            },
        ));
        assert!(as_painted.is_some());
        let [red, green, blue, _] = COPPER;
        let no_alpha = |_: u32, _: u32| [red, green, blue, 0];
        assert_eq!(shows(24, &no_alpha, &corner), as_painted);
        assert_eq!(shows(32, &no_alpha, &corner), as_painted);
        let all_of_it = decode(&png(33, 33));
        assert_eq!(shows(32, &no_alpha, &|_, _| false), all_of_it);
        assert_eq!(shows(32, &|_, _| COPPER, &|_, _| true), all_of_it);
        let one_alpha = |x: u32, y: u32| {
            if (x, y) == (3, 4) {
                COPPER
            } else {
                [red, green, blue, 0]
            }
        };
        let dot = decode(&painted(33, 33, |x, y| {
            if (x, y) == (3, 4) { COPPER } else { [0; 4] }
        }));
        assert_eq!(shows(32, &one_alpha, &|_, _| false), dot);

        // A black shape is a picture, and nothing but zeros is none.
        let black = |_: u32, _: u32| [0; 4];
        for bits in [24, 32] {
            assert!(shows(bits, &black, &corner).is_some(), "{bits}");
            assert!(shows(bits, &black, &|_, _| false).is_none(), "{bits}");
            assert!(shows(bits, &no_alpha, &|_, _| true).is_none(), "{bits}");
        }

        // What fills up a row says nothing, about an empty picture either.
        let filled_up = |bits: usize, color: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut picture = bitmap(size, bits, color, |_, _| false);
            let (colors, mask) = picture[40..].split_at_mut(row(33, bits) * 33);
            for line in colors.chunks_exact_mut(row(33, bits)) {
                line[33 * bits / 8..].fill(0xFF);
            }
            for line in mask.chunks_exact_mut(row(33, 1)) {
                line[4] |= 0x7F;
                line[5..].fill(0xFF);
            }
            decode(&ico(&[(33, bits as u16, picture)]))
        };
        for bits in [24, 32] {
            assert!(filled_up(bits, &black).is_none(), "{bits}");
            assert_eq!(filled_up(bits, &no_alpha), all_of_it, "{bits}");
        }

        // Some files end before the mask, which matters without an alpha.
        let cut = |bits: u16, color: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut picture = bitmap(size, bits.into(), color, |_, _| false);
            picture.pop();
            decode(&ico(&[(33, bits, picture)]))
        };
        assert_eq!(cut(32, &|_, _| COPPER), all_of_it);
        assert!(cut(32, &no_alpha).is_none());
        assert!(cut(24, &no_alpha).is_none());
    }

    /// Whatever the bytes are, the answer is an icon within the limits or
    /// none. The pictures are small, so that many of the changes hit a header.
    #[test]
    fn a_damaged_ico_is_an_icon_or_none() {
        let color = |x: u32, y: u32| [x as u8 * 30, y as u8 * 30, 90, 200];
        let picture = |side, bits| bitmap((side, side), bits, color, |x, y| x == y);
        let files = [
            ico(&[(8, 32, picture(8, 32))]),
            ico(&[(9, 24, picture(9, 24))]),
            ico(&[(8, 32, png(8, 8))]),
            ico(&[
                (4, 24, picture(4, 24)),
                (70, 32, png(70, 70)),
                (5, 32, picture(5, 32)),
            ]),
        ];
        let mut random = numbers_that_look_random();
        for good in files {
            assert!(decode(&good).is_some());
            for length in 0..good.len() {
                assert!(decode(&good[..length]).is_none(), "cut at {length}");
            }
            let (mut icons, mut refused) = (0, 0);
            for _ in 0..3_000 {
                let mut damaged = good.clone();
                for _ in 0..=random(3) {
                    // Every other change goes to the headers in front.
                    let within = [good.len(), 62][random(2)];
                    let edge = [0, 1, 2, 0x7F, 0x80, 0xFF];
                    damaged[random(within)] = match random(8) {
                        at if at < edge.len() => edge[at],
                        _ => random(256) as u8,
                    };
                }
                match decode(&damaged) {
                    Some(icon) => {
                        let (width, height) = icon.pixels();
                        assert!((1..=KEPT_SIDE).contains(&width.max(height)));
                        icons += 1;
                    }
                    None => refused += 1,
                }
            }
            // Both ends of the decoder were reached.
            assert!(icons > 100 && refused > 1_000, "{icons} and {refused}");
        }
    }

    /// A random change to a PNG breaks a checksum, and the decoder stops
    /// there. Here every checksum is right, so that what the chunks say
    /// reaches the code behind it.
    #[test]
    fn a_damaged_png_with_right_checksums_is_an_icon_or_none() {
        // Each row starts with its filter, one of 0 to 4.
        let rows = |bytes: u8| {
            (0..5_u8).flat_map(move |y| (0..=bytes).map(move |x| [y, x][usize::from(x > 0)]))
        };
        let numbers = stored(&rows(5).collect::<Vec<_>>());
        let colors = stored(&rows(20).collect::<Vec<_>>());
        let files: [(u8, Vec<Chunk>); 2] = [
            (
                3,
                vec![
                    (b"PLTE", (0..18).collect()),
                    (b"tRNS", vec![255, 200, 100]),
                    (b"IDAT", numbers),
                ],
            ),
            (6, vec![(b"IDAT", colors)]),
        ];
        let mut random = numbers_that_look_random();
        for (kind, good) in files {
            assert!(decode(&assembled(5, kind, &good)).is_some());
            let (mut icons, mut refused) = (0, 0);
            for _ in 0..6_000 {
                let mut chunks = good.clone();
                let mut kind = kind;
                for _ in 0..=random(2) {
                    let at = random(chunks.len());
                    let data = &mut chunks[at].1;
                    let within = random(data.len().max(1));
                    match random(8) {
                        0 => data.truncate(within),
                        1 => data.resize(data.len() + random(9), 7),
                        2 => data.resize(764 + random(9), 7),
                        3 => {
                            let twin = match random(3) {
                                0 => (b"IHDR", vec![random(3) as u8; 13]),
                                _ => chunks[at].clone(),
                            };
                            chunks.insert(random(chunks.len() + 1), twin);
                        }
                        4 => kind = [0, 2, 3, 4, 6][random(5)],
                        _ => {
                            if let Some(byte) = data.get_mut(within) {
                                *byte = random(256) as u8;
                            }
                        }
                    }
                }
                let mut damaged = assembled(5, kind, &chunks);
                if random(2) == 0 {
                    damaged = ico(&[(5, 32, damaged)]);
                }
                match decode(&damaged) {
                    Some(icon) => {
                        assert_eq!(icon.pixels(), (5, 5));
                        icons += 1;
                    }
                    None => refused += 1,
                }
            }
            assert!(icons > 1_000 && refused > 1_000, "{icons} and {refused}");
        }
    }

    /// Numbers below the one that is asked with, the same on every run.
    fn numbers_that_look_random() -> impl FnMut(usize) -> usize {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        move |below| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) as usize % below
        }
    }

    /// A picture nobody could see is no icon: the glyph of the entry's kind
    /// stands there instead.
    #[test]
    fn a_picture_without_a_visible_pixel_is_no_icon() {
        for side in [32, 128] {
            assert!(decode(&painted(side, side, |_, _| [0; 4])).is_none());
            let dot = painted(side, side, |x, y| {
                [0, 0, 0, if x < 8 && y < 8 { 255 } else { 0 }]
            });
            assert!(decode(&dot).is_some(), "a dot is a picture");
        }
    }

    #[test]
    fn an_icon_is_never_drawn_larger_than_it_is() {
        let icon = |width, height| decode(&png(width, height)).expect("an icon");
        // On a Retina display two pixels make a point.
        assert_eq!(
            icon(64, 64).fitted(px(16.), 2.),
            Some(size(px(16.), px(16.)))
        );
        assert_eq!(
            icon(32, 32).fitted(px(44.), 2.),
            Some(size(px(16.), px(16.))),
            "32 pixels are 16 points, whatever room there is"
        );
        assert_eq!(
            icon(32, 32).fitted(px(28.), 1.),
            Some(size(px(28.), px(28.)))
        );
        assert_eq!(
            icon(64, 48).fitted(px(16.), 2.),
            Some(size(px(16.), px(12.))),
            "the proportions stay"
        );
        for (width, height) in [(64, 32), (32, 64), (MAX_SIDE, 8), (8, MAX_SIDE)] {
            assert_eq!(
                icon(width, height).fitted(px(16.), 2.),
                None,
                "{width}x{height}: a side of 8 points or less shows nothing"
            );
        }
        assert_eq!(
            icon(16, 16).fitted(px(16.), 2.),
            None,
            "8 points are too small to be told apart"
        );
        assert_eq!(
            icon(64, 48).fitted(px(12.), 2.),
            Some(size(px(12.), px(9.))),
            "a small place takes an icon that is not quite square"
        );
        assert_eq!(
            icon(16, 16).fitted(px(12.), 2.),
            None,
            "but not a smaller one"
        );
        for side in [16, 24, 31, 48, 64, 200] {
            for room in [13., 16., 28., 44.] {
                for scale in [1., 1.5, 2., 3.] {
                    let icon = icon(side, side);
                    let Some(drawn) = icon.fitted(px(room), scale) else {
                        continue;
                    };
                    let pixels = f32::from(drawn.width) * scale;
                    assert!(pixels <= icon.pixels().0 as f32, "{side} at {scale}");
                    assert!(drawn.width <= px(room));
                    assert_eq!(point(drawn.width, px(0.)), point(drawn.height, px(0.)));
                }
            }
        }
    }

    /// A snapshot is built after every change. The icons it still has are
    /// not decoded again, also the ones that were refused, and the others go.
    #[test]
    fn icons_are_decoded_once_and_dropped_with_their_entry() {
        let (first, second) = (png(32, 32), png(48, 48));
        let broken = &png(32, 32)[..60];
        let [one, two, three] = [1, 2, 3].map(Uuid::from_u128);
        let mut icons = CustomIcons::default();
        let before = icons.rebuild(|icons| {
            assert!(icons.image(three, broken).is_none());
            icons.image(two, &second);
            icons.image(one, &first).expect("the first icon")
        });
        assert_eq!(icons.decoded.len(), 3);
        let after = icons.rebuild(|icons| {
            assert!(icons.image(three, broken).is_none());
            icons.image(one, &first).expect("the first icon")
        });
        assert!(
            Arc::ptr_eq(before.image(), after.image()),
            "the same image, not a second decode"
        );
        assert_eq!(icons.decoded.len(), 2, "the second icon is gone");
        assert!(icons.before.is_empty());
        icons.rebuild(|icons| {
            assert!(icons.image(one, &padded(MAX_BYTES + 1)).is_none());
            assert!(icons.image(two, &png(MAX_SIDE + 1, 1)).is_none());
            assert!(icons.image(three, b"no picture").is_none());
        });
        assert!(icons.decoded.is_empty(), "not even a hash is kept");
        assert_eq!(icons.left, icons.budget, "and nothing is decoded");
    }

    /// What came up where nothing may be decoded shows as none, also after a
    /// later change, until something in the background catches up. An icon
    /// the other side of a merge has decoded is known.
    #[test]
    fn an_icon_nobody_has_decoded_waits_for_the_background() {
        let icons = [png(32, 32), png(48, 48)];
        let look = |known: &mut CustomIcons| {
            known.rebuild(|known| {
                [0, 1].map(|at| known.image(Uuid::from_u128(at as u128), &icons[at]))
            })
        };
        let both = [0, 1].map(|at| decode(&icons[at]));
        let mut other = CustomIcons::default();
        other.rebuild(|known| known.image(Uuid::from_u128(1), &icons[1]));

        let mut known = CustomIcons::default().only_known();
        for when in ["put in place", "changed later"] {
            assert_eq!(look(&mut known), [None, None], "{when}");
        }
        let mut merged = known.clone().and(&other).only_known();
        assert_eq!(look(&mut merged), [None, both[1].clone()]);
        let mut other = other.and(&known);
        assert_eq!(look(&mut other), [None, both[1].clone()], "it stays known");
        assert_eq!(look(&mut known.catching_up()), both);
    }

    /// Ten thousand entries can share one icon. While a snapshot is built its
    /// data is looked at once: the second time the id is enough.
    #[test]
    fn an_icon_many_entries_share_is_looked_at_once() {
        let mut icons = CustomIcons::default();
        let id = Uuid::from_u128(1);
        let shared = icons.rebuild(|icons| {
            let first = icons.image(id, &png(32, 32)).expect("an icon");
            let again = icons.image(id, b"not looked at").expect("the same");
            assert!(Arc::ptr_eq(first.image(), again.image()));
            first
        });
        // The next snapshot looks again: the icon can be another one now.
        icons.rebuild(|icons| {
            let other = icons.image(id, &png(48, 48)).expect("an icon");
            assert_ne!(other, shared);
        });
    }

    /// Each icon is small, and there can be thousands of them, each a byte
    /// different from the next. What they cost together has an end, and an
    /// icon past it is not decoded. The same ones show after a change.
    #[test]
    fn the_icons_of_a_vault_share_a_budget() {
        let icon = |at: u8| {
            let mut bytes = png(32, 32);
            bytes.push(at);
            bytes
        };
        let each = cost(icon(0).len(), (32, 32));
        let mut icons = CustomIcons::with_budget(3 * each);
        for snapshot in ["opened", "changed"] {
            icons.rebuild(|icons| {
                let shown = (0..5)
                    .map(|at| {
                        let id = Uuid::from_u128(at.into());
                        icons.image(id, &icon(at)).is_some()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(shown, [true, true, true, false, false], "{snapshot}");
                let twin = icons.image(Uuid::from_u128(9), &icon(1));
                assert!(twin.is_some(), "the same data again is free");
            });
            assert_eq!(icons.decoded.len(), 3);
        }
        // An icon that goes makes room for another one.
        icons.rebuild(|icons| {
            for at in 2..5 {
                assert!(icons.image(Uuid::from_u128(at.into()), &icon(at)).is_some());
            }
        });
        // An ICO counts with all of its bytes, also what is not read of it.
        let mut large = plain_ico(32);
        large.resize(large.len() + 1_000, 0);
        let price = EACH + large.len() + 32 * 32 / 4;
        for (budget, shown) in [(price, true), (price - 1, false)] {
            let mut icons = CustomIcons::with_budget(budget);
            let icon = icons.rebuild(|icons| icons.image(Uuid::from_u128(1), &large));
            assert_eq!(icon.is_some(), shown);
        }
        assert_eq!(CustomIcons::default().budget, MAX_COST);
        let largest = cost(MAX_BYTES, (MAX_SIDE, MAX_SIDE));
        assert!(MAX_COST / largest >= 50, "room for many of the largest");
        assert!(MAX_COST / cost(8 * 1024, (128, 128)) >= 1_300);
        // The smallest there are: hardly a byte and a single pixel.
        assert!(
            MAX_COST / cost(0, (1, 1)) < 33_000,
            "an end to their number"
        );
    }

    /// What is decoded ahead for a merged database is what its document then
    /// shows, also when not every icon fits into the budget: nothing is left
    /// to decode, and nothing was decoded for no use, such as the icon of an
    /// old version of an entry.
    #[gpui::test]
    fn a_merged_database_has_the_icons_its_document_shows(cx: &mut gpui::TestAppContext) {
        let icon = |at: u8| {
            let mut bytes = png(32, 32);
            bytes.push(at);
            bytes
        };
        let mut database = Database::new();
        for at in 0..3 {
            let mut root = database.root_mut();
            let mut entry = root.add_entry();
            entry.set_icon_custom_new(icon(10 + at));
            let mut entry = entry.track_changes();
            entry.as_mut().set_icon_custom_new(icon(at));
        }
        assert_eq!(database.num_custom_icons(), 6);
        let two = 2 * cost(icon(0).len(), (32, 32));
        let empty = VaultSnapshot::new(VaultGroup::default());
        let mut document = VaultDocument::new(Database::new(), empty, "pw".into(), None)
            .with_icons(CustomIcons::with_budget(two));

        decodes::watch(cx.executor());
        let merged = DecodedDatabase::new(database, document.known_icons());
        assert_eq!(
            decodes::take().on_main,
            2,
            "two fit, and the test is on main"
        );

        decodes::watch(cx.executor());
        document.replace_database(merged);
        assert_eq!(decodes::take(), decodes::Decodes::default());
        let entries = document.snapshot().live_entries();
        let shown = entries.iter().filter(|entry| entry.favicon.image.is_some());
        assert_eq!((entries.len(), shown.count()), (3, 2));
    }

    /// Aborting the save stops its decoding before the next icon, and what is
    /// decoded by then is no icon set for the vault. An abort that comes
    /// later takes no icon away.
    #[gpui::test]
    fn an_abort_stops_the_decoding_before_the_next_icon(cx: &mut gpui::TestAppContext) {
        let mut database = Database::new();
        for side in [30, 31, 32] {
            let mut root = database.root_mut();
            root.add_entry().set_icon_custom_new(png(side, side));
        }
        let empty = VaultSnapshot::new(VaultGroup::default());
        let mut document = VaultDocument::new(Database::new(), empty, "pw".into(), None);
        let decoded = |abort: &SaveAbortHandle| {
            DecodedDatabase::with_abort(database.clone(), document.known_icons(), abort)
        };

        let abort = SaveAbortHandle::new();
        let discard = abort.clone();
        decodes::watch_each(cx.executor(), move || assert!(discard.try_abort()));
        assert!(decoded(&abort).is_none());
        assert_eq!(decodes::take().on_main, 1, "the icon it was at");

        let abort = SaveAbortHandle::new();
        let merged = decoded(&abort).expect("not aborted");
        assert!(abort.try_abort());
        document.replace_database(merged);
        let entries = document.snapshot().live_entries();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|entry| entry.favicon.image.is_some()));
    }

    /// The same large icon under many ids costs the budget once, but a hash
    /// for each of them, on the main thread and after every change. That has
    /// an end too.
    #[test]
    fn only_so_many_bytes_are_hashed_for_a_snapshot() {
        let icon = padded(MAX_BYTES);
        let within = MAX_HASHED / (EACH + MAX_BYTES);
        let mut icons = CustomIcons::default();
        for snapshot in ["opened", "changed"] {
            icons.rebuild(|icons| {
                let shown = (0..within + 2)
                    .filter(|at| icons.image(Uuid::from_u128(*at as u128), &icon).is_some())
                    .count();
                assert_eq!(shown, within, "{snapshot}");
            });
        }
        // The bytes alone never get there before the budget is spent.
        const { assert!(MAX_HASHED >= 4 * MAX_COST) }
    }

    /// An icon that is refused by its headers is not kept, so it is looked at
    /// again after every change. There is an end to that as well, and it is
    /// far behind what any vault of real icons needs.
    #[test]
    fn only_so_many_refused_icons_are_looked_at_for_a_snapshot() {
        let good = plain_ico(16);
        let mut broken = good.clone();
        broken[6] = 17;
        assert!(Picture::find(&broken).is_none());
        let within = MAX_HASHED / EACH;
        assert!(within > 100_000);
        for (refused, shown) in [(within - 10, true), (within, false)] {
            let mut icons = CustomIcons::default();
            icons.rebuild(|icons| {
                for at in 0..refused {
                    assert!(icons.image(Uuid::from_u128(at as u128), &broken).is_none());
                }
                let last = icons.image(Uuid::from_u128(u128::MAX), &good);
                assert_eq!(last.is_some(), shown, "after {refused}");
            });
        }
    }

    /// Nothing else in the app turns bytes into an image: the vault's icons
    /// would have a way around the limits. The scan reads the sources for the
    /// calls that build one.
    #[test]
    fn no_other_code_builds_an_image_from_bytes() {
        fn files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("a folder") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    files(&path, found);
                } else if path.extension().is_some_and(|ending| ending == "rs") {
                    found.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        files(&root.join("src"), &mut found);
        assert!(found.len() > 100, "the scan found the sources");
        let calls = [
            concat!("Image::from_", "bytes("),
            concat!("ImageFormat::", "from_"),
            concat!("RenderImage::", "new("),
            concat!("load_from_", "memory"),
        ];
        let users: Vec<String> = found
            .iter()
            .filter(|path| {
                let source = std::fs::read_to_string(path).expect("a source file");
                calls.iter().any(|call| source.contains(call))
            })
            .map(|path| {
                path.strip_prefix(root)
                    .expect("in the repo")
                    .display()
                    .to_string()
            })
            .collect();
        assert_eq!(users, ["src/custom_icon.rs"]);
    }
}
