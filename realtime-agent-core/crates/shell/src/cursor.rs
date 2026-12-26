//! What the blue cursor's page is told of places (docs/code/bridge.md, "The blue cursor"). When it is out is
//! the overlay's to say ([`crate::overlay`]).

use ra_core::Progress;
use serde_json::{Value, json};

/// The page draws in lengths that the display's scale makes larger, from its window's corner:
/// what is so far from the corner in real pixels.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub origin: [f64; 2],
    pub scale: f64,
}

impl Page {
    pub fn point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.origin[0] + (x - self.origin[0]) / self.scale,
            self.origin[1] + (y - self.origin[1]) / self.scale,
        ]
    }

    pub fn place(&self, home: [f64; 2]) -> Value {
        json!({"origin": self.origin, "home": self.point(home)})
    }

    pub fn pointer(&self, at: [f64; 2]) -> Value {
        let [x, y] = self.point(at);
        json!({"x": x, "y": y})
    }

    /// A step of a task with its points as the page takes them.
    pub fn step(&self, step: &Progress) -> Value {
        let mut step = json!(step);
        for point in step["points"].as_array_mut().into_iter().flatten() {
            if let (Some(x), Some(y)) = (point[0].as_f64(), point[1].as_f64()) {
                *point = json!(self.point([x, y]));
            }
        }
        step
    }
}
