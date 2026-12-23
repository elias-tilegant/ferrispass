//! The one way an icon stored in a vault becomes an image on the screen.
//!
//! A vault carries icons as bytes some other program wrote, and a shared
//! vault carries the ones someone else picked. They are foreign image data
//! that gets decoded on every open, so [`decode`] is narrow about what it
//! takes:
//!
//! 1. PNG and nothing else. The other formats a KeePass client can store
//!    (JPEG, ICO, GIF, BMP, WebP, SVG) are not read at all.
//! 2. At most [`MAX_BYTES`] bytes and [`MAX_SIDE`] pixels on a side. Both are
//!    checked before anything is decoded: the length of the data, and the
//!    size the header states.
//! 3. The decoder gets the chunks the picture is made of and no others
//!    ([`picture_only`]). A color profile, a text or an animation is packed
//!    data of its own, which can inflate to a thousand times its size.
//! 4. The image that reaches the screen is written new, from the decoded
//!    pixels, no larger than [`KEPT_SIDE`]. The drawing code never gets the
//!    bytes of the vault.
//!
//! Anything else gives `None`, and the entry shows the glyph of its kind. So
//! does a picture without a visible pixel. What is wrong with the data is not
//! said anywhere: no log, no message.
//!
//! One icon is cheap then, but a vault can hold thousands, and packed they
//! take next to no room in the file. All icons of a vault together get
//! [`MAX_COST`]; the ones past it are not drawn.
//!
//! An icon is drawn smaller than it is or as large as it is, never larger
//! ([`FaviconImage::fitted`]), and it never stands in for an entry's title or
//! host, which is all that tells two entries apart: anyone who can write to
//! the vault can store the icon of a well-known site.
//!
//! The snapshot is built again after every change to the vault, on the main
//! thread. [`CustomIcons`] keeps what was decoded, so that costs a hash for
//! each icon and not a decode, however many entries share the icon.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Image, ImageFormat};
use sha2::{Digest as _, Sha256};
use tiny_skia::{Pixmap, PremultipliedColorU8};
use uuid::Uuid;

use crate::domain::FaviconImage;

/// The most bytes an icon may have. KeePassXC stores icons of 128 pixels,
/// which are far below this.
pub const MAX_BYTES: usize = 256 * 1024;

/// The most pixels an icon may have on a side.
pub const MAX_SIDE: u32 = 512;

/// What the icons of one vault may cost together, by [`cost`]: at the very
/// worst about 0.8 seconds of decoding each time the vault is opened. Icons
/// of 128 pixels a side and 8 KB fit 1,800 times.
const MAX_COST: usize = 16 * 1024 * 1024;

/// The most bytes of icons that are hashed each time a snapshot is built,
/// which is after every change: about 0.13 seconds. Only a vault with
/// hundreds of icons that are the same or past [`MAX_COST`] gets there.
const MAX_HASHED: usize = 64 * 1024 * 1024;

/// The longest side of the image that is kept, in pixels. Enough for 28
/// points on a Retina display, the size of a row in the main window.
const KEPT_SIDE: u32 = 64;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// The image in `bytes`, or `None` when it is no PNG, too large or broken.
pub fn decode(bytes: &[u8]) -> Option<FaviconImage> {
    let (width, height) = size_within_limits(bytes)?;
    let pixels = Pixmap::decode_png(&picture_only(bytes)?).ok()?;
    // What the decoder made has to be what the header said.
    if (pixels.width(), pixels.height()) != (width, height) {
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

/// The width and the height of the PNG in `bytes`, by its header, when the
/// data and both sides are within the limits.
fn size_within_limits(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let (width, height) = stated_size(bytes)?;
    (width.max(height) <= MAX_SIDE).then_some((width, height))
}

/// The width and the height a PNG states in its header, read from the first
/// 24 bytes. `None` for anything that does not start like a PNG, and for a
/// side of 0.
fn stated_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(&SIGNATURE)?;
    // The first chunk is IHDR, 13 bytes long, and starts with the two sides.
    let rest = rest.strip_prefix(&[0, 0, 0, 13, b'I', b'H', b'D', b'R'])?;
    let side = |at: usize| -> Option<u32> {
        let side = u32::from_be_bytes(rest.get(at..at + 4)?.try_into().ok()?);
        (side > 0).then_some(side)
    };
    Some((side(0)?, side(4)?))
}

/// The chunks a still picture is made of: the header, the palette, the
/// transparent colors, the pixels and the end.
const PICTURE_CHUNKS: [&[u8; 4]; 5] = [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"];

/// The PNG in `bytes` with its [`PICTURE_CHUNKS`] alone, as they are, and
/// without what stands behind its end. `None` when a chunk runs out of the
/// data or the end is missing. The checksums are the decoder's to check.
fn picture_only(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(&SIGNATURE)?;
    let mut picture = SIGNATURE.to_vec();
    loop {
        // The length of the data, the name, the data, the checksum.
        let length = u32::from_be_bytes(*rest.first_chunk()?) as usize;
        let (chunk, behind) = rest.split_at_checked(length.checked_add(12)?)?;
        let name = &chunk[4..8];
        if PICTURE_CHUNKS.iter().any(|kept| kept[..] == *name) {
            picture.extend_from_slice(chunk);
        }
        if name == b"IEND" {
            return Some(picture);
        }
        rest = behind;
    }
}

/// What an icon of `length` bytes costs at most to decode: one for each byte
/// and one for every 16 pixels. Either takes about 45 ns in a release build
/// on an M-series Mac, the bytes when they are packed as tightly as possible.
fn cost(length: usize, (width, height): (u32, u32)) -> usize {
    length + (width as usize * height as usize).div_ceil(16)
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

/// What an icon decoded to, by the hash of its bytes: `None` for data that
/// [`decode`] refused, so it is not tried again on every change.
type Decoded = HashMap<[u8; 32], Option<FaviconImage>>;

/// The decoded icons of one open vault. It belongs to the vault's document
/// and goes away with it when the vault locks.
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
    /// How many more bytes the snapshot that is built may hash.
    to_hash: usize,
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
        }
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
        // What is over a limit costs nothing, not even a hash.
        let size = size_within_limits(bytes)?;
        self.to_hash = self.to_hash.checked_sub(bytes.len())?;
        let key: [u8; 32] = Sha256::digest(bytes).into();
        if let Some(image) = self.decoded.get(&key) {
            return image.clone();
        }
        self.left = self.left.checked_sub(cost(bytes.len(), size))?;
        let image = self.before.remove(&key).unwrap_or_else(|| decode(bytes));
        self.decoded.insert(key, image.clone());
        image
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use gpui::{point, px, size};

    use super::*;

    /// A PNG of `width` by `height` pixels in one color.
    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        painted(width, height, |_, _| [0xC7, 0x4A, 0x1B, 0xFF])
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
        let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
        // An ICO can hold a PNG; it still is no PNG.
        ico.extend_from_slice(&[0, 1, 0, 0, 22, 0, 0, 0]);
        ico.extend_from_slice(&png(32, 32));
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
            ("ICO", ico),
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
            assert_eq!(size_within_limits(&bytes), None, "{width}x{height}");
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
        assert_eq!(icons.left, icons.budget, "and it costs nothing");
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
        assert_eq!(CustomIcons::default().budget, MAX_COST);
        let largest = cost(MAX_BYTES, (MAX_SIDE, MAX_SIDE));
        assert!(MAX_COST / largest >= 50, "room for many of the largest");
        assert!(MAX_COST / cost(8 * 1024, (128, 128)) >= 1_800);
    }

    /// The same large icon under many ids costs the budget once, but a hash
    /// for each of them, on the main thread and after every change. That has
    /// an end too.
    #[test]
    fn only_so_many_bytes_are_hashed_for_a_snapshot() {
        let icon = padded(MAX_BYTES);
        let within = MAX_HASHED / MAX_BYTES;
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
