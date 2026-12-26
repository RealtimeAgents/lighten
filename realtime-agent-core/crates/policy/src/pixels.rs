//! What a policy can ask about a frame's pixels: how many are near a colour and where, the
//! separate patches of a colour, where a small picture is, one pixel. All on the frame's decoded
//! picture, in its image pixels.

use ra_protocol::Rect;
use serde_json::{Value, json};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// The most patches [`blobs`] lists, the largest first.
const MOST_BLOBS: usize = 32;

/// A frame's picture: 8-bit RGB, three bytes a pixel, row after row from the top left.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// `None` when `rgb` is not three bytes for each of `width` by `height` pixels.
    fn new(width: u32, height: u32, rgb: Vec<u8>) -> Option<Picture> {
        (rgb.len() as u64 == u64::from(width) * u64::from(height) * 3).then_some(Picture {
            width,
            height,
            rgb,
        })
    }

    /// Decodes a frame's JPEG; `None` when it is not one.
    pub(crate) fn decode(jpeg: &[u8]) -> Option<Picture> {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
        let rgb = decoder.decode().ok()?;
        let (width, height) = decoder.dimensions()?;
        Picture::new(width as u32, height as u32, rgb)
    }

    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width as usize + x) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// The pixels of row `y` from `left` to `right`, three bytes each.
    fn row(&self, y: usize, left: usize, right: usize) -> &[u8] {
        let start = y * self.width as usize;
        &self.rgb[(start + left) * 3..(start + right) * 3]
    }

    /// The whole pixels of `rect` that lie in the picture, as `[left, top, right, bottom)`.
    pub(crate) fn span(&self, rect: &Rect) -> [usize; 4] {
        let clamp = |v: f64, max: u32| v.floor().clamp(0.0, f64::from(max)) as usize;
        let clamp_end = |v: f64, max: u32| v.ceil().clamp(0.0, f64::from(max)) as usize;
        [
            clamp(rect.x, self.width),
            clamp(rect.y, self.height),
            clamp_end(rect.x + rect.w, self.width),
            clamp_end(rect.y + rect.h, self.height),
        ]
    }

    /// A hash of the pixels of `rect`, to know a crop seen before.
    pub(crate) fn crop_hash(&self, rect: &Rect) -> u64 {
        // FNV-1a: stable across runs and machines, which the records need.
        let [left, top, right, bottom] = self.span(rect);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in [right - left, bottom - top]
            .iter()
            .flat_map(|side| side.to_le_bytes())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        for y in top..bottom {
            let row = (y * self.width as usize + left) * 3..(y * self.width as usize + right) * 3;
            for &byte in &self.rgb[row] {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        hash
    }

    pub(crate) fn crop(&self, rect: &Rect) -> Picture {
        let [left, top, right, bottom] = self.span(rect);
        let mut rgb = Vec::with_capacity((right - left) * (bottom - top) * 3);
        for y in top..bottom {
            let row = (y * self.width as usize + left) * 3..(y * self.width as usize + right) * 3;
            rgb.extend_from_slice(&self.rgb[row]);
        }
        Picture {
            width: (right - left) as u32,
            height: (bottom - top) as u32,
            rgb,
        }
    }
}

/// Whether a pixel is within `tolerance` of `color`: the largest of its three differences.
fn near(pixel: [u8; 3], color: [u8; 3], tolerance: u8) -> bool {
    (0..3).all(|i| pixel[i].abs_diff(color[i]) <= tolerance)
}

/// How many pixels of `rect` are near `color`, their share of the rectangle, the box around them
/// and their centre.
pub(crate) fn color(picture: &Picture, rect: &Rect, color: [u8; 3], tolerance: u8) -> Value {
    let [left, top, right, bottom] = picture.span(rect);
    let (mut count, mut sum_x, mut sum_y) = (0u64, 0u64, 0u64);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (usize::MAX, usize::MAX, 0, 0);
    // A row at a time: a whole frame is a million pixels, asked about on every frame.
    for y in top..bottom {
        let row = picture.row(y, left, right);
        let mut in_row = 0u64;
        for (i, pixel) in row.as_chunks::<3>().0.iter().enumerate() {
            if near(*pixel, color, tolerance) {
                let x = left + i;
                in_row += 1;
                sum_x += x as u64;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
            }
        }
        if in_row > 0 {
            count += in_row;
            sum_y += in_row * y as u64;
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    let area = ((right - left) * (bottom - top)).max(1) as f64;
    if count == 0 {
        return json!({"count": 0, "share": 0.0, "found": false});
    }
    json!({
        "count": count,
        "share": count as f64 / area,
        "found": true,
        "rect": [min_x, min_y, max_x + 1 - min_x, max_y + 1 - min_y],
        "x": sum_x as f64 / count as f64 + 0.5,
        "y": sum_y as f64 / count as f64 + 0.5,
    })
}

/// The separate patches of pixels near `color` in `rect`, joined at their sides, of at least
/// `min_area` pixels: the largest first, at most [`MOST_BLOBS`].
pub(crate) fn blobs(
    picture: &Picture,
    rect: &Rect,
    color: [u8; 3],
    tolerance: u8,
    min_area: u64,
) -> Value {
    let [left, top, right, bottom] = picture.span(rect);
    let (w, h) = (right - left, bottom - top);
    // Which pixels have the colour, found once, a row at a time; a pixel seen is taken out.
    let mut open: Vec<bool> = Vec::with_capacity(w * h);
    for y in top..bottom {
        open.extend(
            picture
                .row(y, left, right)
                .as_chunks::<3>()
                .0
                .iter()
                .map(|pixel| near(*pixel, color, tolerance)),
        );
    }
    let mut found = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if !open[start] {
            continue;
        }
        open[start] = false;
        stack.push(start);
        let (mut area, mut sum_x, mut sum_y) = (0u64, 0u64, 0u64);
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (usize::MAX, usize::MAX, 0, 0);
        while let Some(at) = stack.pop() {
            let (x, y) = (at % w, at / w);
            area += 1;
            sum_x += x as u64;
            sum_y += y as u64;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            let mut visit = |nx: usize, ny: usize| {
                let next = ny * w + nx;
                if open[next] {
                    open[next] = false;
                    stack.push(next);
                }
            };
            if x > 0 {
                visit(x - 1, y);
            }
            if x + 1 < w {
                visit(x + 1, y);
            }
            if y > 0 {
                visit(x, y - 1);
            }
            if y + 1 < h {
                visit(x, y + 1);
            }
        }
        if area >= min_area {
            found.push((
                area,
                json!({
                    "area": area,
                    "rect": [left + min_x, top + min_y, max_x + 1 - min_x, max_y + 1 - min_y],
                    "x": (left as f64) + sum_x as f64 / area as f64 + 0.5,
                    "y": (top as f64) + sum_y as f64 / area as f64 + 0.5,
                }),
            ));
        }
    }
    // Largest first; among equals, the one found first (top to bottom, left to right).
    found.sort_by_key(|blob| std::cmp::Reverse(blob.0));
    Value::Array(
        found
            .into_iter()
            .take(MOST_BLOBS)
            .map(|(_, blob)| blob)
            .collect(),
    )
}

/// Where `template` best fits inside `rect`: its score from 0 (nothing alike) to 1 (the same
/// pixels), and whether a second place far from it fits at least `min_score` too.
pub(crate) fn find_template(
    picture: &Picture,
    template: &Picture,
    rect: &Rect,
    min_score: f64,
) -> Value {
    let [left, top, right, bottom] = picture.span(rect);
    let (tw, th) = (template.width as usize, template.height as usize);
    if tw == 0 || th == 0 || right - left < tw || bottom - top < th {
        return json!({"found": false, "ambiguous": false, "score": 0.0});
    }
    let most = (tw * th * 3 * 255) as u64;
    // The difference a place may have and still reach `min_score`: a place is given up as soon
    // as it is over.
    let budget = ((1.0 - min_score).max(0.0) * most as f64) as u64;
    // Most places are given up without a look at their pixels: two pictures differ by at
    // least as much as the sums of their channels do, and the sum over any place comes from a
    // table of the sums from the corner, made once. A band of a frame has a hundred thousand
    // places; comparing them pixel by pixel takes longer than a tick may.
    let (w, h) = (right - left, bottom - top);
    let mut sums = vec![[0u32; 3]; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut along = [0u32; 3];
        for (x, pixel) in picture
            .row(top + y, left, right)
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
        {
            let above = sums[y * (w + 1) + x + 1];
            for c in 0..3 {
                along[c] += u32::from(pixel[c]);
                sums[(y + 1) * (w + 1) + x + 1][c] = above[c] + along[c];
            }
        }
    }
    let mut wanted = [0u64; 3];
    for pixel in template.rgb.as_chunks::<3>().0 {
        for c in 0..3 {
            wanted[c] += u64::from(pixel[c]);
        }
    }
    let mut places: Vec<(u64, usize, usize)> = Vec::new();
    for y in top..=bottom - th {
        for x in left..=right - tw {
            let (x0, y0) = (x - left, y - top);
            let corner = |x: usize, y: usize| sums[y * (w + 1) + x];
            let (a, b, c, d) = (
                corner(x0, y0),
                corner(x0 + tw, y0),
                corner(x0, y0 + th),
                corner(x0 + tw, y0 + th),
            );
            let least: u64 = (0..3)
                .map(|i| {
                    // In this order nothing goes below zero.
                    let here = u64::from(d[i] + a[i] - b[i] - c[i]);
                    here.abs_diff(wanted[i])
                })
                .sum();
            if least > budget {
                continue;
            }
            let mut diff = 0u64;
            'rows: for ty in 0..th {
                for tx in 0..tw {
                    let a = picture.at(x + tx, y + ty);
                    let b = template.at(tx, ty);
                    diff += (0..3).map(|i| u64::from(a[i].abs_diff(b[i]))).sum::<u64>();
                    if diff > budget {
                        break 'rows;
                    }
                }
            }
            if diff <= budget {
                places.push((diff, x, y));
            }
        }
    }
    places.sort();
    let Some(&(best, x, y)) = places.first() else {
        return json!({"found": false, "ambiguous": false, "score": 0.0});
    };
    let far =
        |&&(_, ox, oy): &&(u64, usize, usize)| ox.abs_diff(x) > tw / 2 || oy.abs_diff(y) > th / 2;
    let ambiguous = places.iter().skip(1).any(|place| far(&place));
    json!({
        "found": true,
        "ambiguous": ambiguous,
        "score": 1.0 - best as f64 / most as f64,
        "rect": [x, y, tw, th],
        "x": x as f64 + tw as f64 / 2.0,
        "y": y as f64 + th as f64 / 2.0,
    })
}

/// A class of cells: its character and its colours.
pub(crate) type Class = (char, Vec<[u8; 3]>);

/// The class of each cell of a grid of `cols` by `rows` cells over `rect`, as rows of one
/// character a cell from the top: each pixel of a cell's middle half (a quarter of the cell in
/// from each side, away from its edges and what lies across them) counts for the class of the
/// colour nearest it, when that colour is within `tolerance`; the class counted most names the
/// cell when it covers a third of the middle, and `?` does otherwise.
pub(crate) fn cells(
    picture: &Picture,
    rect: &Rect,
    [cols, rows]: [u64; 2],
    classes: &[Class],
    tolerance: u8,
) -> Value {
    let (cw, ch) = (rect.w / cols as f64, rect.h / rows as f64);
    let colors: Vec<(usize, [u8; 3])> = classes
        .iter()
        .enumerate()
        .flat_map(|(class, (_, colors))| colors.iter().map(move |rgb| (class, *rgb)))
        .collect();
    let distance = |a: [u8; 3], b: [u8; 3]| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
    let mut lines = Vec::with_capacity(rows as usize);
    let mut counts = vec![0u32; classes.len()];
    for row in 0..rows {
        let mut line = String::with_capacity(cols as usize);
        for col in 0..cols {
            let middle = Rect {
                x: rect.x + (col as f64 + 0.25) * cw,
                y: rect.y + (row as f64 + 0.25) * ch,
                w: cw / 2.0,
                h: ch / 2.0,
            };
            let [left, top, right, bottom] = picture.span(&middle);
            counts.fill(0);
            for y in top..bottom {
                for pixel in picture.row(y, left, right).as_chunks::<3>().0 {
                    let nearest = colors
                        .iter()
                        .map(|(class, rgb)| (distance(*pixel, *rgb), *class))
                        .min();
                    if let Some((near, class)) = nearest
                        && near <= tolerance
                    {
                        counts[class] += 1;
                    }
                }
            }
            let sampled = ((right - left) * (bottom - top)) as u32;
            // Of equal counts, the first class.
            let best = (0..classes.len()).rev().max_by_key(|class| counts[*class]);
            line.push(match best {
                Some(class) if sampled > 0 && counts[class] * 3 >= sampled => classes[class].0,
                _ => '?',
            });
        }
        lines.push(line);
    }
    json!({"known": true, "rows": lines})
}

pub(crate) fn pixel(picture: &Picture, x: f64, y: f64) -> Option<[u8; 3]> {
    let (x, y) = (x.floor(), y.floor());
    (x >= 0.0 && y >= 0.0 && x < f64::from(picture.width) && y < f64::from(picture.height))
        .then(|| picture.at(x as usize, y as usize))
}
