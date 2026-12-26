//! The JPEGs of the latest frames, for the gate to look at when a change reaches an action's
//! point.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use ra_gate::{Picture, Pictures};
use ra_protocol::{FrameId, Micros};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// How long after a newer frame's capture a frame's JPEG is kept. A basis is the frame a model
/// was shown: its reply's first action arrives seconds later and, with the core's defaults, its
/// eighth, after seven that each waited up to 1.5 s for the screen to settle, some 15 s later.
/// An action whose basis is gone is checked by the change rectangles alone.
const KEEP_US: Micros = 20_000_000;

/// The session keeps each frame's JPEG here and the gate reads them; both under the session's
/// lock, so this one is never contended.
#[derive(Clone, Default)]
pub(crate) struct Jpegs(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    recent: VecDeque<(FrameId, Micros, Bytes)>,
    /// Frames held for a client past [`KEEP_US`], once for each hold.
    held: Vec<(FrameId, Bytes)>,
}

impl Jpegs {
    /// Keeps a frame's JPEG, given in the order of the frames. A frame without one shows the
    /// picture of the frame before.
    pub(crate) fn keep(&self, frame_id: FrameId, captured_us: Micros, block: Bytes) {
        let mut kept = self.lock();
        let recent = &mut kept.recent;
        let jpeg = match recent.back() {
            Some((_, _, previous)) if block.is_empty() => previous.clone(),
            _ => block,
        };
        recent.push_back((frame_id, captured_us, jpeg));
        while recent
            .front()
            .is_some_and(|(_, at_us, _)| at_us + KEEP_US < captured_us)
        {
            recent.pop_front();
        }
    }

    /// A frame's JPEG, while it is kept.
    pub(crate) fn jpeg(&self, frame_id: FrameId) -> Option<Bytes> {
        let kept = self.lock();
        let recent = kept.recent.iter().map(|(id, _, jpeg)| (id, jpeg));
        let held = kept.held.iter().map(|(id, jpeg)| (id, jpeg));
        recent
            .chain(held)
            .find(|(id, _)| **id == frame_id)
            .map(|(_, jpeg)| jpeg.clone())
    }

    /// Keeps a frame's JPEG until [`Jpegs::let_go`], for a client that acts on it later.
    /// Returns false when it is not kept already.
    pub(crate) fn hold(&self, frame_id: FrameId) -> bool {
        let Some(jpeg) = self.jpeg(frame_id) else {
            return false;
        };
        self.lock().held.push((frame_id, jpeg));
        true
    }

    /// Lets go of one hold of a frame's JPEG.
    pub(crate) fn let_go(&self, frame_id: FrameId) {
        let mut kept = self.lock();
        if let Some(at) = kept.held.iter().position(|(id, _)| *id == frame_id) {
            kept.held.swap_remove(at);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Pictures for Jpegs {
    fn picture(&self, frame_id: FrameId) -> Option<Picture> {
        let jpeg = self.jpeg(frame_id)?;
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&jpeg[..]), options);
        let rgb = decoder.decode().ok()?;
        let (width, height) = decoder.dimensions()?;
        // A JPEG's sides are 16-bit.
        Picture::new(width as u32, height as u32, rgb)
    }
}
