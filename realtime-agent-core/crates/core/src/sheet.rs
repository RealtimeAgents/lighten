//! Several frames as one picture, a contact sheet: each made smaller, in a grid read left to
//! right and top to bottom, with its label written in its top left corner. One picture costs a
//! model what one frame costs, or a little more, where six frames would cost six. The picture
//! and the font also draw the numbers on a frame ([`crate::marks`]).

use bytes::Bytes;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The space between two frames, in pixels, of the background's grey.
const GAP: u32 = 4;
const BACKGROUND: [u8; 3] = [48, 48, 48];
/// A label's letters are this many pixels to a dot of the font.
const DOT: u32 = 2;
/// Around a label's letters, on its black box.
const PAD: u32 = 3;
/// The sheet's quality: a little above the frames' own (0.6), as each frame is smaller.
const QUALITY: u8 = 80;
/// Frames go two to a row, each at least this wide, which is half the default screenshot's
/// width (1024): text on a frame is read off the sheet at half its size or more.
const COLUMNS: u32 = 2;
const MIN_TILE: u32 = 512;

/// The frames as one JPEG, two to a row in a picture `width` pixels wide, or wider so that
/// each is [`MIN_TILE`] wide, each with its label, in the order given. A frame that does not
/// decode is left out; `None` when none does.
pub(crate) fn contact_sheet(frames: &[(Bytes, String)], width: u32) -> Option<Bytes> {
    let pictures = frames
        .iter()
        .filter_map(|(jpeg, label)| Some((Picture::decode(jpeg)?, label.clone())));
    sheet_of_two(pictures.collect(), width)
}

/// [`contact_sheet`] of pictures.
pub(crate) fn sheet_of_two(pictures: Vec<(Picture, String)>, width: u32) -> Option<Bytes> {
    let columns = COLUMNS.min(pictures.len().max(1) as u32);
    let tile_w = ((width - (columns - 1) * GAP) / columns).max(MIN_TILE);
    sheet(&pictures, columns, tile_w)
}

/// The same with so many frames to a row, each `tile_w` pixels wide.
pub(crate) fn sheet(pictures: &[(Picture, String)], columns: u32, tile_w: u32) -> Option<Bytes> {
    let first = &pictures.first()?.0;
    let columns = columns.min(pictures.len() as u32);
    let rows = (pictures.len() as u32).div_ceil(columns);
    // Every frame keeps the first one's shape: a session's frames have one size until the
    // displays change, and those end the task.
    let tile_h = (u64::from(tile_w) * u64::from(first.height) / u64::from(first.width)) as u32;
    let width = columns * tile_w + (columns - 1) * GAP;
    let height = rows * tile_h + (rows - 1) * GAP;
    let mut sheet = Picture {
        width,
        height,
        rgb: BACKGROUND.repeat((width * height) as usize),
    };
    for (n, (picture, label)) in pictures.iter().enumerate() {
        let n = n as u32;
        let left = (n % columns) * (tile_w + GAP);
        let top = (n / columns) * (tile_h + GAP);
        sheet.draw_scaled(picture, left, top, tile_w, tile_h);
        sheet.label(label, left, top);
    }
    sheet.encode()
}

/// 8-bit RGB, three bytes a pixel, row after row from the top left.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgb: Vec<u8>,
}

impl Picture {
    pub(crate) fn decode(jpeg: &[u8]) -> Option<Self> {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
        let rgb = decoder.decode().ok()?;
        let (width, height) = decoder.dimensions()?;
        Some(Self {
            width: width as u32,
            height: height as u32,
            rgb,
        })
    }

    /// The part `w` by `h` pixels large whose top left corner is at `left`, `top`, all of it on
    /// the picture.
    pub(crate) fn part(&self, [left, top]: [u32; 2], [w, h]: [u32; 2]) -> Self {
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in top..top + h {
            let at = |x: u32| ((y * self.width + x) * 3) as usize;
            rgb.extend_from_slice(&self.rgb[at(left)..at(left + w)]);
        }
        Self {
            width: w,
            height: h,
            rgb,
        }
    }

    /// `None` when it is larger than a JPEG can be.
    pub(crate) fn encode(&self) -> Option<Bytes> {
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, QUALITY)
            .encode(
                &self.rgb,
                u16::try_from(self.width).ok()?,
                u16::try_from(self.height).ok()?,
                jpeg_encoder::ColorType::Rgb,
            )
            .ok()?;
        Some(Bytes::from(jpeg))
    }

    /// Draws `from` into the `w` by `h` pixels at `left`, `top`: each pixel the mean of the
    /// pixels of `from` it covers, which keeps thin text legible where taking one in four
    /// would drop strokes.
    fn draw_scaled(&mut self, from: &Picture, left: u32, top: u32, w: u32, h: u32) {
        let span = |at: u32, to: u32, of: u32| {
            let start = (u64::from(at) * u64::from(of) / u64::from(to)) as usize;
            let end = (u64::from(at + 1) * u64::from(of) / u64::from(to)) as usize;
            start..end.max(start + 1).min(of as usize)
        };
        for y in 0..h {
            let rows = span(y, h, from.height);
            for x in 0..w {
                let columns = span(x, w, from.width);
                let mut sum = [0u32; 3];
                for row in rows.clone() {
                    let start = (row * from.width as usize + columns.start) * 3;
                    let end = (row * from.width as usize + columns.end) * 3;
                    for pixel in from.rgb[start..end].as_chunks::<3>().0 {
                        for (total, value) in sum.iter_mut().zip(pixel) {
                            *total += u32::from(*value);
                        }
                    }
                }
                let count = (rows.len() * columns.len()) as u32;
                let at = (((top + y) * self.width + left + x) * 3) as usize;
                for (k, total) in sum.into_iter().enumerate() {
                    self.rgb[at + k] = (total / count) as u8;
                }
            }
        }
    }

    /// Writes `text` in white on a black box at the top left corner `left`, `top`.
    fn label(&mut self, text: &str, left: u32, top: u32) {
        let advance = (GLYPH_W + 1) * DOT;
        let box_w = (text.chars().count() as u32 * advance + 2 * PAD).min(self.width - left);
        let box_h = (GLYPH_H * DOT + 2 * PAD).min(self.height - top);
        self.fill(left, top, box_w, box_h, [0, 0, 0]);
        self.text(text, left + PAD, top + PAD, DOT, [255, 255, 255]);
    }

    /// Writes `text`, `dot` pixels to a dot of the font, the first letter's top left corner at
    /// `left`, `top`. Characters the font does not have are left as spaces.
    pub(crate) fn text(&mut self, text: &str, left: u32, top: u32, dot: u32, colour: [u8; 3]) {
        for (k, character) in text.chars().enumerate() {
            let Some(rows) = glyph(character) else {
                continue;
            };
            let x0 = left + k as u32 * (GLYPH_W + 1) * dot;
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..GLYPH_W {
                    if bits & (1 << (GLYPH_W - 1 - column)) != 0 {
                        self.fill(x0 + column * dot, top + row as u32 * dot, dot, dot, colour);
                    }
                }
            }
        }
    }

    /// Fills the part of the rectangle that lies in the picture.
    pub(crate) fn fill(&mut self, left: u32, top: u32, w: u32, h: u32, colour: [u8; 3]) {
        for y in top..(top + h).min(self.height) {
            for x in left..(left + w).min(self.width) {
                let at = ((y * self.width + x) * 3) as usize;
                self.rgb[at..at + 3].copy_from_slice(&colour);
            }
        }
    }
}

pub(crate) const GLYPH_W: u32 = 5;
pub(crate) const GLYPH_H: u32 = 7;

/// The letters of a label (`3: 4.2 s ago`) in a font of 5 by 7 dots, as character displays draw
/// them but for the 0, whose stroke through it makes it an 8 on a compressed picture, each row's dots from the left as the five low bits.
pub(crate) fn glyph(character: char) -> Option<[u8; 7]> {
    Some(match character {
        '0' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        's' => [0x00, 0x00, 0x0E, 0x10, 0x0E, 0x01, 0x1E],
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'g' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        _ => return None,
    })
}
