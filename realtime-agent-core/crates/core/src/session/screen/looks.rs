//! What a model asks to see beside what it is shown anyway, each in a line that only looks. Whoever reads
//! such a line, the reply of an agent (`request/reading.rs`), a call of Live's (`live/mod.rs`) or a step a
//! team thinks up, has it carried out here and takes what came of it from here: which look it is
//! matters in this file and in those that carry one out. Those are close-ups (`zoom.rs`), controls looked for
//! by name and the text of a page (`action/find.rs`, `page_text.rs`), and the looks a team brings
//! ([`crate::look`]).

use std::sync::Arc;

use bytes::Bytes;
use ra_commands::Points;
use ra_model::Part;
use ra_protocol::{Geometry, Rect};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use super::zoom::{self, For};
use crate::cx::Refused;
use crate::look;
use crate::numbers::Numbered;
use crate::session::Session;

/// The most of a team's looks that one reply asks for: as many as close-ups.
const MOST: usize = zoom::MOST;

/// A line that only looks.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::session) enum Wanted {
    /// Of this part, in the pixels of the frame the model wrote it on.
    CloseUp(Rect),
    /// The controls called so.
    Control(String),
    /// One of the team's own, by its place among them, with what follows its word.
    Own(usize, String),
}

impl Wanted {
    /// Why these cannot go in one call of Live's, or not with something that `acts`: for the model, and for
    /// the user.
    pub(in crate::session) fn not_together(
        all: &[(String, Self)],
        acts: bool,
    ) -> Option<(String, Wording)> {
        let any = |is: fn(&Self) -> bool| all.iter().any(|(_, wanted)| is(wanted));
        let finds = any(|wanted| matches!(wanted, Self::Control(_)));
        let zooms = any(|wanted| matches!(wanted, Self::CloseUp(_)));
        let own = all.iter().find_map(|(line, wanted)| match wanted {
            Self::Own(..) => Some(look::begins(line).0),
            _ => None,
        });
        if finds && (acts || zooms) {
            let why = "`find` goes in a call of its own: see what it finds first, then act in \
                       another call.";
            return Some((why.into(), say!("live.find_and_act")));
        }
        if zooms && acts {
            let why = "`zoom` goes in a call of its own: look at the close-ups first, then act in \
                       another call.";
            return Some((why.into(), say!("live.zoom_and_act")));
        }
        let word = own.filter(|_| acts)?;
        let why = format!(
            "`{word}` goes in a call of its own: see what it shows first, then act in another call."
        );
        Some((why, say!("live.look_and_act", word = word)))
    }

    /// Whether `look` is of the same kind.
    pub(in crate::session) fn is_like(&self, look: &Look) -> bool {
        matches!(
            (self, look),
            (Self::CloseUp(_), Look::CloseUp(_))
                | (Self::Control(_), Look::Control(_))
                | (Self::Own(..), Look::Own(_))
        )
    }

    /// Why a reply cannot ask for it, as its `n`th of this kind, `after` an action of its own.
    pub(in crate::session) fn why_not(&self, after: bool, n: usize) -> Option<String> {
        let most = match self {
            Self::CloseUp(_) => zoom::MOST,
            Self::Control(_) => usize::MAX,
            Self::Own(..) => MOST,
        };
        let why = match self {
            _ if !after && n <= most => return None,
            Self::CloseUp(_) if after => {
                "a close-up after an action of the same reply would show the screen before the \
                 action has done its work: zoom on the next screenshot"
            }
            Self::Control(_) => {
                "a search after an action of the same reply would look at the window before the \
                 action has done its work: find it on the next screenshot"
            }
            Self::Own(..) if after => {
                "a look after an action of the same reply would show the screen before the action \
                 has done its work: look on the next screenshot"
            }
            Self::CloseUp(_) => return Some(format!("a reply asks for at most {most} close-ups")),
            Self::Own(..) => return Some(format!("a reply asks for at most {most} looks")),
        };
        Some(why.into())
    }
}

/// One that was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Look {
    CloseUp(u64),
    Control(u64),
    Own(u64),
}

/// The looks a team brings, and those under way.
#[derive(Default)]
pub(in crate::session) struct Own {
    all: Vec<Arc<dyn look::Look>>,
    next: u64,
    asked: Vec<Asked>,
}

struct Asked {
    id: u64,
    of: For,
    line: String,
    sent: Instant,
    came: Option<Result<look::Shown, String>>,
}

impl Own {
    pub(in crate::session) fn new(all: Vec<Arc<dyn look::Look>>) -> Result<Self, String> {
        match look::wrong(&all) {
            Some(why) => Err(why),
            None => Ok(Self {
                all,
                ..Self::default()
            }),
        }
    }

    fn asked(&self, id: u64) -> Option<&Asked> {
        self.asked.iter().find(|asked| asked.id == id)
    }
}

/// What looks showed, to go with one request.
#[derive(Clone, Default)]
pub(in crate::session) struct Showed {
    close_ups: Vec<zoom::Asked>,
    own: Vec<(String, Bytes)>,
}

impl Showed {
    /// Each picture that came, with its words.
    pub(in crate::session) fn pictures(&self) -> Vec<(String, Bytes)> {
        let close_ups = self.close_ups.iter().filter_map(|asked| match &asked.got {
            Some(Ok(close_up)) => Some((asked.words(close_up), close_up.jpeg.clone())),
            _ => None,
        });
        close_ups.chain(self.own.iter().cloned()).collect()
    }

    /// The same as the pieces of a request.
    pub(in crate::session) fn parts(&self) -> Vec<Part> {
        let parts = |(words, jpeg)| [Part::Text(words), Part::Jpeg(jpeg)];
        self.pictures().into_iter().flat_map(parts).collect()
    }

    /// The same for a model that writes `points`, whoever asked for it.
    pub(in crate::session) fn told_in(&self, points: Points) -> Self {
        let close_ups = self.close_ups.iter().map(|asked| asked.told_in(points));
        Self {
            close_ups: close_ups.collect(),
            own: self.own.clone(),
        }
    }
}

/// Why a reply that asked for these does nothing on the screen: what it decides without having seen
/// them is a guess.
pub(in crate::session) fn not_before(looks: &[Look]) -> Option<&'static str> {
    let any = |is: fn(&Look) -> bool| looks.iter().any(is);
    if any(|look| matches!(look, Look::CloseUp(_))) {
        Some(
            "this reply asked for close-ups: act once you have seen them, with the next screenshot",
        )
    } else if any(|look| matches!(look, Look::Control(_))) {
        Some("this reply looks for a control: act once you have seen what was found")
    } else {
        (!looks.is_empty()).then_some("this reply looks: act once you have seen what that showed")
    }
}

impl Session {
    /// The look of a team's that `line` is.
    pub(in crate::session) fn own_look(&self, line: &str) -> Option<Wanted> {
        let (word, with) = look::begins(line);
        let mut all = self.looks.all.iter();
        let which = all.position(|look| look.word() == word)?;
        Some(Wanted::Own(which, with.to_string()))
    }

    /// The lines of the team's looks, for the instructions.
    pub(in crate::session) fn looks_told(&self) -> String {
        let all = self.looks.all.iter();
        all.map(|look| format!("  {}\n", look.told().trim()))
            .collect()
    }

    /// Their words.
    pub(in crate::session) fn look_words(&self) -> Vec<String> {
        let all = self.looks.all.iter();
        all.map(|look| look.word().to_string()).collect()
    }

    /// Looks, for `of`, whose agent is `i`: `line` is what it wrote, on a frame laid out as `basis` and
    /// in these `points`, the `n`th line that looks. An error is for the model.
    pub(in crate::session) fn look(
        &mut self,
        i: usize,
        of: For,
        (n, line): (usize, &str),
        wanted: Wanted,
        (basis, points): (Geometry, Points),
    ) -> Result<Look, String> {
        match wanted {
            Wanted::CloseUp(rect) => {
                let id = self.zoom(of, n, line, rect, basis, points)?;
                Ok(Look::CloseUp(id))
            }
            Wanted::Control(words) => Ok(Look::Control(self.find(i, of, words))),
            Wanted::Own(which, with) => {
                if self.screen_hidden() {
                    return Err("the screen is hidden from you now".into());
                }
                let look = self.looks.all[which].clone();
                self.looks.next += 1;
                let id = self.looks.next;
                let asked = look::Asked {
                    line: line.trim().into(),
                    with,
                    image: basis.image.map(f64::from),
                    written_in: points.extent(basis.image),
                    at: self.since_the_task_began(),
                };
                self.looks.asked.push(Asked {
                    id,
                    of,
                    line: asked.line.clone(),
                    sent: Instant::now(),
                    came: None,
                });
                self.older_than_now(i);
                self.replaced.looks(i, (id, look), self.work, asked);
                Ok(Look::Own(id))
            }
        }
    }

    /// What one of the team's showed; none when its time was over.
    pub(in crate::session) fn own_look_came(
        &mut self,
        id: u64,
        shown: Option<Result<look::Shown, Refused>>,
    ) {
        let mut asked = self.looks.asked.iter_mut();
        // Nobody may want it any more.
        let Some(asked) = asked.find(|asked| asked.id == id && asked.came.is_none()) else {
            return;
        };
        let came = match shown {
            Some(Ok(shown)) => Ok(shown),
            Some(Err(Refused(why))) => Err(why),
            None => Err("it did not answer in time".into()),
        };
        let mut record = json!({
            "kind": "look", "line": asked.line, "look": id,
            "ms": (Instant::now() - asked.sent).as_secs_f64() * 1000.0,
        });
        match &came {
            Ok(shown) => {
                record["text"] = json!(shown.text);
                record["pictures"] = json!(shown.pictures.len());
            }
            Err(why) => record["refused"] = json!(why),
        }
        asked.came = Some(came);
        self.record(record);
    }

    /// Whether one of `of`'s looks has shown nothing yet.
    pub(in crate::session) fn looks_wait(&self, of: &For) -> bool {
        let mut own = self.looks.asked.iter();
        self.zooms.waiting(of)
            || self.finds.waiting(of)
            || own.any(|asked| asked.of == *of && asked.came.is_none())
    }

    /// Whether nothing more is to come of it.
    pub(in crate::session) fn look_is_over(&self, look: Look) -> bool {
        match look {
            Look::CloseUp(id) => (self.zooms.find(id)).is_none_or(|asked| asked.got.is_some()),
            Look::Control(id) => self.finds.is_over(id),
            Look::Own(id) => (self.looks.asked(id)).is_none_or(|asked| asked.came.is_some()),
        }
    }

    /// Whether it showed what was asked for.
    pub(in crate::session) fn look_showed(&self, look: Look) -> bool {
        match look {
            Look::CloseUp(id) => {
                let asked = self.zooms.find(id);
                asked.is_some_and(|asked| matches!(asked.got, Some(Ok(_))))
            }
            Look::Control(id) => self.finds.is_over(id) && !self.finds.found_none(id),
            Look::Own(id) => {
                let asked = self.looks.asked(id);
                asked.is_some_and(|asked| matches!(asked.came, Some(Ok(_))))
            }
        }
    }

    /// The controls it found, whose places each model is told in its own points.
    pub(in crate::session) fn look_found(&self, look: Look) -> Vec<Numbered> {
        match look {
            Look::Control(id) => self.finds.found(id).to_vec(),
            Look::CloseUp(_) | Look::Own(_) => Vec::new(),
        }
    }

    /// What became of it, for the line the model wrote. What it showed goes to the model `with` this.
    pub(in crate::session) fn look_outcome(&self, look: Look, with: &str) -> String {
        match look {
            Look::CloseUp(id) => match self.zooms.find(id) {
                Some(asked) => asked.outcome(with),
                None => "close-up taken".into(),
            },
            Look::Control(id) => self.finds.outcome(id),
            Look::Own(id) => match self.looks.asked(id).map(|asked| &asked.came) {
                Some(Some(Ok(shown))) => {
                    let pictures = match shown.pictures.len() {
                        0 => String::new(),
                        1 => format!("a picture, {with}"),
                        many => format!("{many} pictures, {with}"),
                    };
                    match (shown.text.trim(), pictures.is_empty()) {
                        ("", true) => "nothing to show".into(),
                        ("", false) => pictures,
                        (text, true) => text.into(),
                        (text, false) => format!("{text} ({pictures})"),
                    }
                }
                Some(Some(Err(why))) => format!("not shown: {why}"),
                Some(None) => "no answer yet".into(),
                None => "shown".into(),
            },
        }
    }

    /// What `of`'s looks showed so far, in the order they were asked for.
    pub(in crate::session) fn showed(&self, of: &For) -> Showed {
        let own = self.looks.asked.iter().filter(|asked| asked.of == *of);
        let pictures = own.flat_map(|asked| {
            let shown = asked.came.iter().flatten();
            let words = format!("What `{}` showed:", asked.line);
            shown.flat_map(move |shown| {
                let words = words.clone();
                (shown.pictures.iter()).map(move |picture| (words.clone(), picture.clone()))
            })
        });
        Showed {
            own: pictures.collect(),
            close_ups: self.zooms.of(of.clone()).cloned().collect(),
        }
    }

    /// `of`'s looks are over: what they showed went to the model, or is no longer wanted.
    pub(in crate::session) fn looks_done(&mut self, of: &For) {
        self.zooms.take(of);
        self.finds.forget(of);
        self.looks.asked.retain(|asked| asked.of != *of);
        self.only_wanted_looks();
    }

    /// Breaks off those nobody waits for any more.
    fn only_wanted_looks(&mut self) {
        let asked = &self.looks.asked;
        self.replaced
            .only_looks(|id| asked.iter().any(|asked| asked.id == id));
    }

    /// A new task began: the agents' are over, Live's are not.
    pub(in crate::session) fn agents_looks_done(&mut self) {
        self.zooms.forget_agents();
        self.finds.forget_agents();
        self.agents_looks_end();
    }

    /// The task is over: what the team's own looks for its agents still ask, of models too, is broken off.
    pub(in crate::session) fn agents_looks_end(&mut self) {
        let mut asked = std::mem::take(&mut self.looks.asked);
        asked.retain(|asked| matches!(asked.of, For::Live(_)));
        self.looks.asked = asked;
        self.only_wanted_looks();
    }
}
