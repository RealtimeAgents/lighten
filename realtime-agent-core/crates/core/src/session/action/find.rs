//! `find "WORDS"`: a model looks for a control by its name in the whole window, not only in the
//! list it was given. The shell searches the window's controls ([`LocateQuery::Name`]); what it
//! finds is numbered beside the list's ([`crate::Numbers::found`]) and goes back as the line's
//! result: with the agent's next request, or with the result of Live's call.

use std::time::Duration;

use ra_commands::Points;
use ra_model::Observation;
use ra_protocol::{CoreMessage, Element, Geometry, Locate, LocateFailed, LocateQuery, Located};
use serde_json::json;
use tokio::time::Instant;

use crate::numbers::Numbered;
use crate::session::screen::zoom::For;
use crate::session::{Session, Timer};
use crate::{locate, prompt};

/// How long the shell has to answer: a search of a long page takes it up to about a second.
const WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(in crate::session) struct Finds {
    asked: Vec<Asked>,
}

/// One search asked of the shell.
struct Asked {
    request_id: u64,
    of: For,
    words: String,
    /// The window that is searched, on a screen laid out so.
    window: Option<(i64, u32)>,
    geometry: Geometry,
    /// How the model is told where a control is; not at all when it is shown no places.
    points: Option<Points>,
    sent: Instant,
    /// The line's result, once it came.
    got: Option<String>,
    /// There was nothing to find.
    none: bool,
    /// What it found.
    found: Vec<Numbered>,
    /// It is no search but asks for this part of the page's text ([`crate::session::screen::page_text`]).
    part: Option<usize>,
}

/// What a search found, for a model that is told places in `points`, on a frame of this size.
pub(in crate::session) fn told(
    found: &[Numbered],
    image: [u32; 2],
    points: Option<Points>,
) -> String {
    let told: Vec<String> = found
        .iter()
        .map(|one| prompt::found(one, image, points))
        .collect();
    format!("found {}", told.join("; "))
}

impl Finds {
    /// Whether one of `of`'s searches has no answer yet.
    pub(in crate::session) fn waiting(&self, of: &For) -> bool {
        self.asked
            .iter()
            .any(|asked| asked.of == *of && asked.got.is_none())
    }

    /// What became of the search `request_id`.
    pub(in crate::session) fn outcome(&self, request_id: u64) -> String {
        let asked = self.asked.iter().find(|a| a.request_id == request_id);
        let got = asked.and_then(|asked| asked.got.clone());
        got.unwrap_or_else(|| "no answer yet".into())
    }

    /// The part of a page's text that `request_id` asks for and has not come.
    pub(in crate::session) fn reads(&self, request_id: u64) -> Option<usize> {
        let mut asked = self.asked.iter();
        let asked = asked.find(|a| a.request_id == request_id && a.got.is_none())?;
        asked.part
    }

    /// The controls the search `request_id` found.
    pub(in crate::session) fn found(&self, request_id: u64) -> &[Numbered] {
        let asked = self.asked.iter().find(|a| a.request_id == request_id);
        asked.map_or(&[], |asked| &asked.found)
    }

    /// Whether nothing more is to come of the search `request_id`.
    pub(in crate::session) fn is_over(&self, request_id: u64) -> bool {
        let mut asked = self.asked.iter();
        !asked.any(|asked| asked.request_id == request_id && asked.got.is_none())
    }

    /// Whether the search `request_id` is over and found nothing.
    pub(in crate::session) fn found_none(&self, request_id: u64) -> bool {
        let mut asked = self.asked.iter();
        asked.any(|asked| asked.request_id == request_id && asked.none)
    }

    /// Forgets `of`'s searches: what they found went to the model, or is no longer wanted.
    pub(in crate::session) fn forget(&mut self, of: &For) {
        self.asked.retain(|asked| asked.of != *of);
    }

    /// Forgets the turn-based agents' searches: a new task began.
    pub(in crate::session) fn forget_agents(&mut self) {
        self.asked.retain(|asked| matches!(asked.of, For::Live(_)));
    }
}

impl Session {
    /// Looks for the controls called `words` in the window in front, for `of`, whose agent is
    /// `i`. Returns the search's request.
    pub(in crate::session) fn find(&mut self, i: usize, of: For, words: String) -> u64 {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let window = frame.window();
        let (frame_id, table) = (frame.meta.frame_id, frame.meta.elements.clone());
        let request_id = self.expects(i, of, words.clone(), None);
        // Asked by name only with a window; else, and by a shell that does not search, what the
        // frame shows is searched.
        match window.filter(|(_, window)| self.locates.shell && *window != 0) {
            Some((pid, window)) => {
                self.send(CoreMessage::Locate(Locate {
                    request_id,
                    frame_id,
                    query: LocateQuery::Name {
                        name: words,
                        pid,
                        window,
                        out_of_sight: true,
                    },
                }));
                self.after(WAIT, Timer::Tick);
            }
            None => {
                let mut elements = table.map_or(Vec::new(), |table| table.items);
                elements.retain(|e| locate::bears(e, &words));
                self.found(request_id, Ok(elements));
            }
        }
        request_id
    }

    /// A search of agent `i`'s for `of` in the window in front, or its question for `part` of a
    /// page's text, is on its way to the shell. Returns its request.
    pub(in crate::session) fn expects(
        &mut self,
        i: usize,
        of: For,
        words: String,
        part: Option<usize>,
    ) -> u64 {
        let request_id = self.locates.request();
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let agent = &self.agents[i];
        self.finds.asked.push(Asked {
            request_id,
            of,
            words,
            window: frame.window(),
            geometry: frame.meta.geometry,
            points: (agent.config.observation != Some(Observation::Som)).then_some(agent.points),
            sent: Instant::now(),
            got: None,
            none: false,
            found: Vec::new(),
            part,
        });
        request_id
    }

    /// It is looked at once more when the shell has had its time.
    pub(in crate::session) fn waits_for_shell(&mut self) {
        self.after(WAIT, Timer::Tick);
    }

    /// The text of the page that the request `request_id` asked for, for its line; or why there is
    /// none.
    pub(in crate::session) fn page_text(&mut self, request_id: u64, text: Result<String, String>) {
        let hidden = self.screen_hidden();
        let mut asked = self.finds.asked.iter_mut();
        let asked = asked
            .find(|asked| asked.request_id == request_id)
            .expect("the caller saw it");
        let got = match text {
            Ok(_) if hidden => "not read: the screen is hidden from you now".into(),
            Ok(text) => text,
            Err(why) => format!("not read: {why}"),
        };
        let record = json!({
            "kind": "read_page", "request_id": request_id, "part": asked.part, "result": got,
            "ms": (Instant::now() - asked.sent).as_secs_f64() * 1000.0,
        });
        asked.got = Some(got);
        self.record(record);
    }

    /// The shell's answer, when it is to a search of a model's.
    pub(in crate::session) fn on_found(&mut self, located: Located) -> Option<Located> {
        if !self.searching(located.request_id) {
            return Some(located);
        }
        self.found(located.request_id, Ok(located.elements));
        None
    }

    pub(in crate::session) fn on_find_failed(
        &mut self,
        failed: LocateFailed,
    ) -> Option<LocateFailed> {
        if !self.searching(failed.request_id) {
            return Some(failed);
        }
        self.found(failed.request_id, Err(failed.reason));
        None
    }

    fn searching(&self, request_id: u64) -> bool {
        self.finds
            .asked
            .iter()
            .any(|asked| asked.request_id == request_id && asked.got.is_none())
    }

    /// A search the shell has not answered in time found nothing.
    pub(in crate::session) fn finds_overdue(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self
            .finds
            .asked
            .iter()
            .filter(|asked| asked.got.is_none() && now >= asked.sent + WAIT)
            .map(|asked| asked.request_id)
            .collect();
        for request_id in late {
            let why = "the window did not answer in time".to_string();
            match self.finds.reads(request_id) {
                Some(_) => self.page_text(request_id, Err(why)),
                None => self.found(request_id, Err(why)),
            }
        }
    }

    /// The search `request_id` is over: what it found gets its numbers, and the model its words.
    fn found(&mut self, request_id: u64, answer: Result<Vec<Element>, String>) {
        let hidden = self.screen_hidden();
        let frame = self.world.frame.as_ref().expect("asked on a frame");
        let (window, geometry) = (frame.window(), frame.meta.geometry);
        let numbers = &mut self.world.numbers;
        let mut asked = self.finds.asked.iter_mut();
        let asked = asked
            .find(|asked| asked.request_id == request_id)
            .expect("the caller saw it");
        let mut none = true;
        let got = match answer {
            Err(why) => format!("not found: {why}"),
            Ok(_) if hidden => "not found: the screen is hidden from you now".into(),
            Ok(_) if (asked.window, asked.geometry) != (window, geometry) => {
                "not found: another window came to the front meanwhile".into()
            }
            Ok(elements) if elements.is_empty() => {
                "no control of the window in front is called so".into()
            }
            Ok(elements) => {
                none = false;
                asked.found = numbers.found(&elements);
                told(&asked.found, geometry.image, asked.points)
            }
        };
        let record = json!({
            "kind": "find",
            "request_id": request_id,
            "words": asked.words,
            "result": got,
            "ms": (Instant::now() - asked.sent).as_secs_f64() * 1000.0,
        });
        (asked.got, asked.none) = (Some(got), none);
        self.record(record);
    }
}
