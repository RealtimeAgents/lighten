//! The frames' pictures, for the check of an action at a point.
//!
//! Whether the picture around a point changed is decided by how many pixels of the patch around it
//! differ. Whether what was at the point is still there although the picture around it did change
//! is decided by how well pieces of the two pictures fit, brighter or darker as they may be.

use std::sync::OnceLock;

use ra_protocol::{FrameId, Point};

/// The patch compared around a point, in image pixels.
const PATCH: [usize; 2] = [240, 108];
/// Two pixels are the same while their red, green and blue differ by at most this much in all,
/// which JPEG's noise stays under.
const SAME_PIXEL: u32 = 84;
/// The share of the patch's pixels that may differ: as much as a blinking caret, less than a
/// button.
const MAY_DIFFER: f64 = 0.003;

/// The piece that is the target itself, about as large as a small button, and the tiles the patch around it
/// is looked through in. Both in image pixels, as is all below. The numbers from here on were set by trial on
/// pairs of screens on which a target had stayed or had gone.
const TARGET: usize = 24;
const TILE: usize = 12;
/// How well the target and a tile must fit what was there, as a correlation from -1 to 1. A control
/// that is known to be the same one may show another text, as a field does whose value changed.
const TARGET_FITS: f32 = 0.8;
const KNOWN_FITS: f32 = 0.65;
const TILE_FITS: f32 = 0.65;
/// A target whose greys spread less than this is of one colour, but for JPEG's noise.
const PLAIN: f32 = 6.0;
/// A tile whose greys spread less than this shows nothing that one could read or press: the ghost
/// of the page under a menu that is half there, the edge of a shadow.
const FAINT: f32 = 12.0;
/// Two pieces are of the same colour while their greys are this close, a third of [`SAME_PIXEL`].
const SAME_GREY: f32 = 28.0;
/// The contrast a piece keeps at least: with less it is greyed out, or lies behind something.
const AS_CLEAR: f32 = 0.7;
/// Tiles that may show something new: one, for a caret or the corner of a frame.
const MAY_BE_NEW: usize = 1;
/// How far a target may have slid, as one in a menu that is still opening does, and be hit by the
/// click that was meant for it all the same.
pub(crate) const SLID: usize = 4;
/// How far around the patch is looked for when it moved, and how much better than in its old place
/// it has to fit there.
const FAR: usize = 48;
const MOVED_FITS: f32 = 0.9;
const FITS_BETTER: f32 = 0.03;

/// A frame's picture: 8-bit RGB, three bytes a pixel, row after row from the top left.
#[derive(Clone)]
pub struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    rgb: Vec<u8>,
    /// Made when first needed, and kept: a click is checked as it comes, at its turn and for its place.
    greys: OnceLock<Greys>,
    halved: OnceLock<Greys>,
}

impl Picture {
    /// `None` when `rgb` is not three bytes for each of `width` by `height` pixels.
    pub fn new(width: u32, height: u32, rgb: Vec<u8>) -> Option<Picture> {
        (rgb.len() as u64 == u64::from(width) * u64::from(height) * 3).then_some(Picture {
            width,
            height,
            rgb,
            greys: OnceLock::new(),
            halved: OnceLock::new(),
        })
    }

    fn greys(&self) -> &Greys {
        self.greys.get_or_init(|| Greys::of(self))
    }

    fn halved(&self) -> &Greys {
        self.halved.get_or_init(|| self.greys().halved())
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture {} by {}", self.width, self.height)
    }
}

/// Where the gate gets a frame's picture. It asks only when a change since an action's basis
/// frame reaches one of the action's points, for the basis frame and the newest one, and perhaps
/// for those that the agent's last commands were sent on.
pub trait Pictures: Send + Sync {
    /// The picture of a frame the gate was given, or `None` when it was not kept or cannot be
    /// read.
    fn picture(&self, frame_id: FrameId) -> Option<Picture>;
}

impl std::fmt::Debug for dyn Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pictures")
    }
}

/// The patch compared around `at` in an image `width` by `height`, as `[left, top, width,
/// height]`: centred on the point, then moved, not cut, to lie inside the image.
pub(crate) fn patch(image: [usize; 2], at: Point) -> [usize; 4] {
    around(PATCH, image, at)
}

fn around(size: [usize; 2], [width, height]: [usize; 2], [x, y]: Point) -> [usize; 4] {
    let [w, h] = [size[0].min(width), size[1].min(height)];
    let start = |at: f64, side: usize, whole: usize| {
        (at - side as f64 / 2.0)
            .round()
            .clamp(0.0, (whole - side) as f64) as usize
    };
    [start(x, w, width), start(y, h, height), w, h]
}

/// How many pixels of the patch around `at` differ between the two pictures, when more differ
/// than may; `None` when the patch looks the same. The pictures are of one size.
pub(crate) fn changed_around(before: &Picture, after: &Picture, at: Point) -> Option<usize> {
    let width = before.width as usize;
    let [left, top, w, h] = patch([width, before.height as usize], at);
    let (before, after) = (before.rgb.as_chunks::<3>().0, after.rgb.as_chunks::<3>().0);
    let different: usize = (top..top + h)
        .map(|row| {
            let row = row * width + left..row * width + left + w;
            before[row.clone()]
                .iter()
                .zip(&after[row])
                .filter(|(a, b)| {
                    let apart: u32 = (0..3).map(|i| u32::from(a[i].abs_diff(b[i]))).sum();
                    apart > SAME_PIXEL
                })
                .count()
        })
        .sum();
    let may = ((w * h) as f64 * MAY_DIFFER).ceil() as usize;
    (different > may).then_some(different)
}

/// What became of what stood at and around a point.
pub(crate) struct Fate {
    /// The target itself is still there, as clear as it was or clearer.
    pub(crate) there: bool,
    /// It is if something else says that what is there is the same control.
    pub(crate) there_if_known: bool,
    /// Nothing stands around it that did not before: things may have become clearer, or be gone.
    pub(crate) nothing_new: bool,
    /// How far all of it slid, right and down.
    pub(crate) by: Point,
}

/// What became, in `after`, of what `before` shows at and around `at`; `in_place`: it must be
/// where it was to the pixel. The pictures are of one size.
pub(crate) fn fate(before: &Picture, after: &Picture, at: Point, in_place: bool) -> Fate {
    let (was, is) = (before.greys(), after.greys());
    let around_it = patch(was.size, at);
    let slid = if in_place { 0 } else { SLID };
    let [right, down] = was.best_fit(is, around_it, slid).by;
    let then_and_now = |[x, y, w, h]: [usize; 4]| {
        let now = [
            x.wrapping_add_signed(right),
            y.wrapping_add_signed(down),
            w,
            h,
        ];
        (
            was.look([x, y, w, h]),
            is.look(now),
            was.fits([x, y, w, h], is, now),
        )
    };

    let (then, now, fits) = then_and_now(around([TARGET, TARGET], was.size, at));
    let there = |least| match then.spread < PLAIN && now.spread < PLAIN {
        true => then.same_grey(&now),
        false => now.as_clear_as(&then) && fits >= least,
    };
    let (there, there_if_known) = (there(TARGET_FITS), there(KNOWN_FITS));
    let [left, top, w, h] = around_it;
    let new = (top..top + h)
        .step_by(TILE)
        .flat_map(|y| (left..left + w).step_by(TILE).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let tile = [x, y, TILE.min(left + w - x), TILE.min(top + h - y)];
            let (then, now, fits) = then_and_now(tile);
            match now.spread < FAINT {
                true => !then.same_grey(&now),
                false => !now.as_clear_as(&then) || fits < TILE_FITS,
            }
        })
        .count();
    Fate {
        there,
        there_if_known,
        nothing_new: new <= MAY_BE_NEW,
        by: [right as f64, down as f64],
    }
}

/// How far, right and down, the patch around `at` moved from `before` to `after`, to two pixels:
/// `None` when it fits nowhere else nearby, or no better than in its old place, which is where it
/// is too when it slid a little, unless it must be `in_place`.
pub(crate) fn moved(
    before: &Picture,
    after: &Picture,
    at: Point,
    in_place: bool,
) -> Option<[i64; 2]> {
    let around_it = patch(before.greys().size, at).map(|side| side / 2);
    let best = before.halved().best_fit(after.halved(), around_it, FAR / 2);
    let by = best.by.map(|by| 2 * by as i64);
    let slid = if in_place { 0 } else { SLID };
    let stayed = by.iter().all(|by| by.unsigned_abs() as usize <= slid);
    (!stayed && best.fits >= MOVED_FITS && best.fits > best.in_place + FITS_BETTER).then_some(by)
}

/// A picture in shades of grey, from 0 to 255.
#[derive(Clone)]
struct Greys {
    size: [usize; 2],
    greys: Vec<u8>,
}

/// Where a part of a picture fits another picture best.
struct BestFit {
    /// How far from its old place, right and down.
    by: [isize; 2],
    fits: f32,
    /// How well it fits in its old place.
    in_place: f32,
}

/// The mean of a part's greys and their standard deviation.
struct Look {
    mean: f32,
    spread: f32,
}

impl Look {
    fn same_grey(&self, other: &Look) -> bool {
        (self.mean - other.mean).abs() <= SAME_GREY
    }

    fn as_clear_as(&self, before: &Look) -> bool {
        self.spread >= AS_CLEAR * before.spread
    }
}

impl Greys {
    fn of(picture: &Picture) -> Greys {
        let pixels = picture.rgb.as_chunks::<3>().0.iter();
        let grey = |[r, g, b]: &[u8; 3]| {
            ((77 * u32::from(*r) + 150 * u32::from(*g) + 29 * u32::from(*b)) >> 8) as u8
        };
        Greys {
            size: [picture.width as usize, picture.height as usize],
            greys: pixels.map(grey).collect(),
        }
    }

    /// The picture at half its size.
    fn halved(&self) -> Greys {
        let size = self.size.map(|side| side / 2);
        let greys = (0..size[1]).flat_map(|y| {
            let [above, below] = [2 * y, 2 * y + 1].map(|y| self.row(0, y, 2 * size[0]));
            let pairs = above
                .as_chunks::<2>()
                .0
                .iter()
                .zip(below.as_chunks::<2>().0);
            pairs.map(|(a, b)| {
                let four = [a[0], a[1], b[0], b[1]].map(u32::from);
                (four.iter().sum::<u32>() / 4) as u8
            })
        });
        Greys {
            size,
            greys: greys.collect(),
        }
    }

    fn row(&self, x: usize, y: usize, w: usize) -> &[u8] {
        &self.greys[y * self.size[0] + x..][..w]
    }

    fn look(&self, [x, y, w, h]: [usize; 4]) -> Look {
        let (mut sum, mut squares) = (0, 0);
        for y in y..y + h {
            for grey in self.row(x, y, w) {
                let grey = u32::from(*grey);
                sum += grey;
                squares += grey * grey;
            }
        }
        let [sum, squares, count] = [f64::from(sum), f64::from(squares), (w * h) as f64];
        let mean = sum / count;
        Look {
            mean: mean as f32,
            spread: (squares / count - mean * mean).max(0.0).sqrt() as f32,
        }
    }

    /// How well `part` fits `there` of the other picture, a part of the same size, from -1 to 1,
    /// whichever of them is the brighter or has the more contrast: the correlation of their greys.
    /// 0 when either is of one grey.
    fn fits(&self, part: [usize; 4], other: &Greys, there: [usize; 4]) -> f32 {
        self.fits_as(&self.look(part), part, other, there)
    }

    /// The same with the look of `part`, which is one for all places it is looked for at.
    fn fits_as(&self, a: &Look, part: [usize; 4], other: &Greys, there: [usize; 4]) -> f32 {
        let [x, y, w, h] = part;
        // A patch of 240 by 108 pixels stays below what 32 bits hold.
        let mut products = 0;
        for row in 0..h {
            let now = other.row(there[0], there[1] + row, w);
            for (a, b) in self.row(x, y + row, w).iter().zip(now) {
                products += u32::from(*a) * u32::from(*b);
            }
        }
        let b = other.look(there);
        let both = f64::from(a.spread) * f64::from(b.spread);
        if both == 0.0 {
            return 0.0;
        }
        let mean = f64::from(products) / (w * h) as f64;
        ((mean - f64::from(a.mean) * f64::from(b.mean)) / both) as f32
    }

    /// Where `part` fits the other picture best, at most `far` from its old place; of places that
    /// fit equally well, as all do on a plain ground, the nearest one.
    fn best_fit(&self, other: &Greys, part: [usize; 4], far: usize) -> BestFit {
        let [left, top, w, h] = part;
        let along = |at: usize, side: usize, whole: usize| {
            at.saturating_sub(far)..=(at + far).min(whole - side)
        };
        let look = self.look(part);
        let in_place = self.fits_as(&look, part, other, part);
        let mut best = BestFit {
            by: [0, 0],
            fits: in_place,
            in_place,
        };
        let score = |fits: f32, [right, down]: [isize; 2]| {
            fits - (right.unsigned_abs() + down.unsigned_abs()) as f32 / 1000.0
        };
        for y in along(top, h, self.size[1]) {
            for x in along(left, w, self.size[0]) {
                let by = [x as isize - left as isize, y as isize - top as isize];
                let fits = self.fits_as(&look, part, other, [x, y, w, h]);
                if score(fits, by) > score(best.fits, best.by) {
                    best = BestFit { by, fits, in_place };
                }
            }
        }
        best
    }
}
