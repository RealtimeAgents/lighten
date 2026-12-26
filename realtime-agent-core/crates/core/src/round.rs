//! One round of a turn-based member: what it is shown, and what it answers.
//!
//! A member that looks and thinks goes its own rounds, and several may at once. Both steps are
//! the member's and not the hand's ([`crate::hand`]): one member may be shown a part of the
//! screen, another may have three models vote on its answer, whatever hand carries it out. Every
//! agent of the configuration that is asked turn by turn goes through them; Live does not.

mod think;

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_commands::Space;
use ra_model::{Part, Request};
use ra_protocol::{FrameId, Point, Rect};

use crate::broke::caught;
use crate::cx::{Cx, NoAnswer, Step, Work};
use crate::locate::centre;
use crate::numbers::Numbered;
use crate::prompt::{self, Controls, OnPicture};
use crate::session::Hedge;
use crate::sheet::Picture;

pub use think::{
    Acted, AskedAs, Began, Changed, Earlier, Failing, Given, Info, KeptPolicy, Line, Means, Past,
    Policy, Running, Said, Screen, Stepped, Steps, Tool, Tried,
};

/// The steps of a member's round, each done by the base unless it is rewritten. Its state is in
/// its own fields; `self` is an [`Arc`], so that a step answered later can keep it.
pub trait Round: Send + Sync {
    /// What records call it.
    fn name(&self) -> &str;

    /// Read once, when the session starts.
    fn limits(&self) -> RoundLimits {
        RoundLimits::default()
    }

    /// What the member is shown. The base: what the session has put together, `view` as it is,
    /// with all of the screen. Some of it may be left out ([`View::only`]).
    fn see(self: Arc<Self>, _cx: &Cx, _view: &View<'_>) -> Step<View<'static>> {
        Step::Base
    }

    /// What the member answers. The base asks its own model, and its backup beside it when it is
    /// slow to begin, and carries out each line as it arrives; where this is rewritten the whole
    /// reply is there before its first line runs. It is not asked while the backup stands in for
    /// a model that is down, which is what no answer, or one that comes too late, leads to.
    fn decide(self: Arc<Self>, _cx: &Cx, _view: &View<'_>) -> Step<Result<Reply, NoAnswer>> {
        Step::Base
    }

    /// The round of a member without a model: a team that thinks up its steps itself. It is asked
    /// where another's model would be, with what there is to know, and what it gives is carried out
    /// a line at a time, as a model's lines are while it writes them. `None`: it does not think.
    fn think(self: Arc<Self>, _cx: &Cx, _info: Info) -> Option<Steps> {
        None
    }

    /// How many of the task's older key screens it wants to see ([`Cx::screens`]). Read once, when
    /// the session starts: none are kept unless somebody says so.
    fn keeps(&self) -> usize {
        0
    }
}

/// How long a step may take, and what then holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundLimits {
    /// Then the member is shown what the base would have shown it.
    pub see: Duration,
    /// Then the request counts as one the member's model did not answer: its backup is asked, or
    /// the same once more.
    pub decide: Duration,
}

impl Default for RoundLimits {
    fn default() -> Self {
        Self {
            see: Duration::from_secs(5),
            decide: Duration::from_secs(30),
        }
    }
}

/// What a member's model is about to be asked.
#[derive(Clone)]
pub struct View<'a> {
    pub(crate) work: Option<Work>,
    pub(crate) who: Cow<'a, str>,
    pub(crate) acts: bool,
    pub(crate) frame: FrameId,
    /// The frame's size.
    pub(crate) image: [u32; 2],
    /// The pointer and the controls on what is shown of the frame, in the frame's pixels.
    pub(crate) pointer: Option<Point>,
    pub(crate) controls: Cow<'a, [Numbered]>,
    pub(crate) truncated: bool,
    pub(crate) near: Option<Point>,
    pub(crate) own: Hedge,
    pub(crate) backup: Option<Hedge>,
}

impl View<'_> {
    /// `None` for a request made on words the user is still saying: no work of theirs yet.
    pub fn work(&self) -> Option<Work> {
        self.work
    }

    /// The member whose round it is.
    pub fn who(&self) -> &str {
        &self.who
    }

    /// Whether it is the one to act: another's actions are not carried out.
    pub fn acts(&self) -> bool {
        self.acts
    }

    /// The name of the model it goes to.
    pub fn model(&self) -> &str {
        self.own.model.name()
    }

    /// The frame it shows...
    pub fn frame(&self) -> FrameId {
        self.frame
    }

    /// ...and the part of it, in the frame's pixels: all of it, unless [`View::only`] cut it down.
    pub fn shown(&self) -> Rect {
        let Space { image, from, .. } = self.own.space;
        Rect {
            x: from[0],
            y: from[1],
            w: image[0].into(),
            h: image[1].into(),
        }
    }

    /// The numbered controls of the window in front that are on what is shown, in the frame's
    /// pixels.
    pub fn controls(&self) -> &[Numbered] {
        &self.controls
    }

    pub fn request(&self) -> &Request {
        &self.own.request
    }

    pub fn request_mut(&mut self) -> &mut Request {
        &mut self.own.request
    }

    /// The same for the backup model, which may write points in another way and be shown the
    /// screen in another; `None` when there is none, or when it is the one that is asked.
    pub fn backup_mut(&mut self) -> Option<&mut Request> {
        self.backup.as_mut().map(|backup| &mut backup.request)
    }

    /// Shows only `part` of the screen, given in the frame's pixels: the picture is cut down to
    /// it, the controls and the pointer outside it are not told, and the points the model answers
    /// with are read as points of the part. `false`, with nothing changed, when none of it is
    /// shown now, the picture cannot be read, or the request no longer says where things are the
    /// way the session put it. What the request has beside the screenshot stays: the screen when
    /// the user began to speak, and the frames of the last seconds the model asked for, are all of
    /// the screen. A picture takes some milliseconds to cut, which the whole session waits for
    /// here and not with [`View::only_later`].
    pub fn only(&mut self, part: Rect) -> bool {
        let shown = self.shown();
        let side = |at: f64, size: f64, from: f64, long: f64| {
            let start = at.clamp(from, from + long).floor();
            let end = (at + size).clamp(start, from + long).ceil();
            (start, end - start)
        };
        let (x, w) = side(part.x, part.w, shown.x, shown.w);
        let (y, h) = side(part.y, part.h, shown.y, shown.h);
        if w < 1.0 || h < 1.0 {
            return false;
        }
        let (from, image) = ([x, y], [w as u32, h as u32]);
        let inside = |at: &Point| (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1]);
        let pointer = self.pointer.filter(inside);
        let controls: Vec<Numbered> = (self.controls.iter())
            .filter(|one| inside(&centre(&one.element.rect)))
            .cloned()
            .collect();
        // The model and its backup are mostly shown the same picture: it is cut once.
        let mut done = None;
        let mut cut = |asked: &Hedge| {
            let whole = OnPicture {
                frame: self.image,
                space: asked.space,
                observation: asked.observation,
                pointer: self.pointer,
                controls: Controls {
                    numbered: &self.controls,
                    truncated: self.truncated,
                    near: self.near,
                },
            };
            let part = OnPicture {
                space: Space {
                    image,
                    from,
                    ..asked.space
                },
                pointer,
                controls: Controls {
                    numbered: &controls,
                    ..whole.controls
                },
                ..whole
            };
            cut_down(&asked.request, &whole, &part, &mut done)
        };
        let Some(own) = cut(&self.own) else {
            return false;
        };
        let backup = match &self.backup {
            None => None,
            Some(backup) => match cut(backup) {
                None => return false,
                parts => parts,
            },
        };
        let backup = self.backup.as_mut().zip(backup);
        for (asked, parts) in [(&mut self.own, own)].into_iter().chain(backup) {
            (asked.space.image, asked.space.from) = (image, from);
            let turn = asked.request.turns.last_mut();
            turn.expect("it was cut just now").parts = parts;
        }
        self.pointer = pointer;
        self.controls = Cow::Owned(controls);
        true
    }

    /// The same, and the session goes on while the picture is cut: for a step that is answered
    /// later ([`Step::later`]).
    pub async fn only_later(&mut self, part: Rect) -> bool {
        let mut view = self.clone().into_owned();
        let cut = tokio::task::spawn_blocking(move || {
            // Whoever asked for it does without, as where there is nothing to cut.
            caught(|| view.only(part).then_some(view))
        });
        match cut.await {
            Ok(Ok(Some(view))) => {
                *self = view;
                true
            }
            _ => false,
        }
    }

    pub fn into_owned(self) -> View<'static> {
        View {
            who: Cow::Owned(self.who.into_owned()),
            controls: Cow::Owned(self.controls.into_owned()),
            work: self.work,
            acts: self.acts,
            frame: self.frame,
            image: self.image,
            pointer: self.pointer,
            truncated: self.truncated,
            near: self.near,
            own: self.own,
            backup: self.backup,
        }
    }
}

/// The parts of the request's last turn, with the screenshot cut down from `whole` to `part` and
/// the words before it said of that. `done` is the picture that was cut so already, and what came
/// of it.
fn cut_down(
    request: &Request,
    whole: &OnPicture,
    part: &OnPicture,
    done: &mut Option<(Bytes, Bytes)>,
) -> Option<Vec<Part>> {
    let mut parts = request.turns.last()?.parts.clone();
    let (at, text) = (parts.iter().enumerate().rev()).find_map(|(k, one)| match one {
        Part::Text(text) => Some((k, prompt::cut_down(text, whole, part)?)),
        Part::Jpeg(_) => None,
    })?;
    parts[at] = Part::Text(text);
    // A model that is given the controls alone has none.
    if let Some(Part::Jpeg(jpeg)) = parts.get_mut(at + 1) {
        *jpeg = match done {
            Some((before, after)) if before == jpeg => after.clone(),
            _ => {
                let picture = Picture::decode(jpeg)?;
                if [picture.width, picture.height] != whole.space.image {
                    return None;
                }
                let [x, y] = [0, 1].map(|k| (part.space.from[k] - whole.space.from[k]) as u32);
                let after = picture.part([x, y], part.space.image).encode()?;
                done.insert((jpeg.clone(), after)).1.clone()
            }
        };
    }
    Some(parts)
}

/// A member's whole reply, in place of the one its model would have streamed: its lines are read
/// and carried out as that one's are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
}
