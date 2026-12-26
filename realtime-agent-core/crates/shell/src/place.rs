//! Places on the screen and in a frame's image. A place on the screen is in the system's own
//! units with the main display's top-left corner as 0, 0 and y growing downward; which units
//! those are is the shell's to say (`ra_protocol::Display`: points on a Mac, pixels on Windows).

use ra_protocol::{Geometry, Point, Rect};

/// A width and a height in pixels.
pub type Size = [u32; 2];

/// `size` scaled down to fit within `limit`, keeping its shape; one that fits stays as it is.
pub fn fitted(size: Size, limit: Size) -> Size {
    let [w, h] = size.map(f64::from);
    let scale = (f64::from(limit[0]) / w)
        .min(f64::from(limit[1]) / h)
        .min(1.0);
    [(w * scale).round() as u32, (h * scale).round() as u32]
}

/// A rectangle of whole pixels of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pixels {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Pixels {
    /// The pixels of an image of `size` that `rect` touches; `None` when it touches none.
    pub fn covering(rect: &Rect, size: Size) -> Option<Self> {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return None;
        }
        // A cast from a number that is out of range stops at the range's end.
        let (left, top) = (rect.x.floor() as u32, rect.y.floor() as u32);
        let right = ((rect.x + rect.w).ceil() as u32).min(size[0]);
        let bottom = ((rect.y + rect.h).ceil() as u32).min(size[1]);
        (right > left && bottom > top).then(|| Self {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        })
    }

    pub fn all(size: Size) -> Self {
        let [w, h] = size;
        Self { x: 0, y: 0, w, h }
    }

    pub fn holds(&self, other: &Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.w <= self.x + self.w
            && other.y + other.h <= self.y + self.h
    }

    pub fn touches(&self, other: &Self) -> bool {
        other.x < self.x + self.w
            && self.x < other.x + other.w
            && other.y < self.y + self.h
            && self.y < other.y + other.h
    }

    /// The smallest one that holds both.
    pub fn joined(&self, other: &Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self {
            x,
            y,
            w: (self.x + self.w).max(other.x + other.w) - x,
            h: (self.y + self.h).max(other.y + other.h) - y,
        }
    }

    pub fn area(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x.into(),
            y: self.y.into(),
            w: self.w.into(),
            h: self.h.into(),
        }
    }
}

/// Where a frame's image sits on the screen.
pub trait Shows {
    fn scale(&self) -> Point;
    /// The place on the screen under a position in the image.
    fn on_screen(&self, at: Point) -> Point;
    fn rect_on_screen(&self, rect: &Rect) -> Rect;
    /// The position in the image of a place on the screen; `None` when the image does not show it.
    fn in_image(&self, at: Point) -> Option<Point>;
    /// A rectangle of the screen in the image's pixels, neither rounded nor cut to the image.
    fn rect_in_image(&self, rect: &Rect) -> Rect;
    /// The pixels of the image a rectangle of the screen touches.
    fn pixels_of(&self, rect: &Rect) -> Option<Pixels>;
}

impl Shows for Geometry {
    /// How many units of the screen a pixel of the image is.
    fn scale(&self) -> Point {
        [
            self.source.w / f64::from(self.image[0]),
            self.source.h / f64::from(self.image[1]),
        ]
    }

    fn on_screen(&self, [x, y]: Point) -> Point {
        // Multiplying first keeps a whole pixel that is a whole unit exact.
        [
            self.source.x + x * self.source.w / f64::from(self.image[0]),
            self.source.y + y * self.source.h / f64::from(self.image[1]),
        ]
    }

    fn rect_on_screen(&self, rect: &Rect) -> Rect {
        let ([x, y], [across, down]) = (self.on_screen([rect.x, rect.y]), self.scale());
        Rect {
            x,
            y,
            w: rect.w * across,
            h: rect.h * down,
        }
    }

    fn in_image(&self, at: Point) -> Option<Point> {
        let [across, down] = self.scale();
        self.source.holds(at).then(|| {
            [
                (at[0] - self.source.x) / across,
                (at[1] - self.source.y) / down,
            ]
        })
    }

    fn rect_in_image(&self, rect: &Rect) -> Rect {
        let [across, down] = self.scale();
        Rect {
            x: (rect.x - self.source.x) / across,
            y: (rect.y - self.source.y) / down,
            w: rect.w / across,
            h: rect.h / down,
        }
    }

    fn pixels_of(&self, rect: &Rect) -> Option<Pixels> {
        Pixels::covering(&self.rect_in_image(rect), self.image)
    }
}

pub fn middle(rect: &Rect) -> Point {
    [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]
}

pub fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// What both rectangles hold; `None` when they share no area.
pub fn shared(a: &Rect, b: &Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = (
        (a.x + a.w).min(b.x + b.w) - x,
        (a.y + a.h).min(b.y + b.h) - y,
    );
    (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h })
}

/// The parts of `rect` that none of `over` covers.
pub fn uncovered(rect: Rect, over: &[Rect]) -> Vec<Rect> {
    let mut parts = vec![rect];
    for above in over {
        parts = parts
            .into_iter()
            .flat_map(|part| {
                let Some(hidden) = shared(&part, above) else {
                    return vec![part];
                };
                let (right, bottom) = (part.x + part.w, part.y + part.h);
                let (after, below) = (hidden.x + hidden.w, hidden.y + hidden.h);
                let around = [
                    (part.x, part.y, part.w, hidden.y - part.y),
                    (part.x, below, part.w, bottom - below),
                    (part.x, hidden.y, hidden.x - part.x, hidden.h),
                    (after, hidden.y, right - after, hidden.h),
                ];
                around
                    .into_iter()
                    .filter(|(_, _, w, h)| *w > 0.0 && *h > 0.0)
                    .map(|(x, y, w, h)| Rect { x, y, w, h })
                    .collect()
            })
            .collect();
    }
    parts
}
