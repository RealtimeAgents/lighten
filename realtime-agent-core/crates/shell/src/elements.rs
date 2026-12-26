//! The controls of a window as a shell reads them: which window may be read, what goes with a
//! frame, what a control is called. Pure rules; a shell's own reader walks the system's tree. The
//! Mac's `Shell/ElementRules.swift` and `Shell/Surroundings.swift`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ra_protocol::{
    Element, ElementRole, Elements, ElementsWhen, Frontmost, Geometry, MAX_LOCATED, MAX_WITHIN,
    PerceiveMode, Point, Rect,
};

use crate::place::{Shows, middle};

/// A name is cut to this many characters, and a longer value is not sent at all: the frame's
/// message stays small and a field's whole text is not the model's business.
pub const TEXT_LIMIT: usize = 80;

/// The controls of one window, read at one time, `rect` on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub pid: i64,
    pub window: u32,
    /// In the order of the system's tree.
    pub items: Vec<Element>,
    /// Every password field found, listed or not: what the frame blacks out before it leaves the
    /// machine.
    pub secure: Vec<Rect>,
    /// The window has more: the read stopped at its limit of controls, of objects or of time.
    pub truncated: bool,
}

/// Why a window's controls were not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    NoWindow,
    OwnApp,
    ExcludedApp,
    /// The app did not answer in time, or not to this program.
    Unreadable,
}

impl Skip {
    pub fn in_words(self) -> &'static str {
        match self {
            Self::NoWindow => "no window is there",
            Self::OwnApp => "the window is this app's own",
            Self::ExcludedApp => "the app is left out of the picture",
            Self::Unreadable => "the app did not answer, or this app may not read it",
        }
    }
}

/// The app and window whose controls go with a frame that reports `front`, or why none.
pub fn target(
    front: Option<&Frontmost>,
    own: i64,
    excluded: &[String],
) -> Result<(i64, u32), Skip> {
    let front = front.ok_or(Skip::NoWindow)?;
    if front.pid == own {
        return Err(Skip::OwnApp);
    }
    if front
        .bundle_id
        .as_ref()
        .is_some_and(|app| excluded.contains(app))
    {
        return Err(Skip::ExcludedApp);
    }
    let window = front.window.as_ref().ok_or(Skip::NoWindow)?;
    Ok((front.pid, window.id))
}

/// What a frame does about the front window's controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// It goes with the table read before, and is masked by it.
    Keep,
    /// It waits for a read of its own.
    Wait,
    /// It goes with the table read before, and a read for it starts beside the frames.
    ReadBeside,
}

/// `known`: the newest read that ended was of the frame's window. `holds`: its table still
/// describes the frame ([`Table::still_holds`]). `reading`: a read beside the frames is under way.
/// In motion a frame waits only while nothing is known of the password fields of its window, which
/// it must not show: when that window has just come to the front.
pub fn step(
    mode: PerceiveMode,
    reads: ElementsWhen,
    known: bool,
    holds: bool,
    reading: bool,
) -> Step {
    let keeps = holds && reads != ElementsWhen::EveryFrame;
    match mode {
        PerceiveMode::Normal if keeps => Step::Keep,
        PerceiveMode::Normal => Step::Wait,
        PerceiveMode::Motion if !known => Step::Wait,
        PerceiveMode::Motion if reading || keeps => Step::Keep,
        PerceiveMode::Motion => Step::ReadBeside,
    }
}

/// What a frame that was sent does about the rest of its window's controls, which are read on
/// beside the frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholeStep {
    /// Nothing: a read under way goes on.
    Keep,
    /// A read under way stops, and what the newest one found no longer counts.
    Stop,
    Start,
}

/// `quick` is what the frame's own read found, `None` when it has none or they are not to be read
/// on; `last` what the frame's own read had found when the newest read of the whole window began.
/// `under_way`: that read has not ended. `changed`: the picture changed since it began. `rested`:
/// since it ended, as long has passed as it took.
pub fn whole_step(
    quick: Option<&Table>,
    last: Option<&Table>,
    under_way: bool,
    changed: bool,
    rested: bool,
) -> WholeStep {
    let Some(quick) = quick else {
        return WholeStep::Stop;
    };
    if !last.is_some_and(|last| last.in_place(quick)) {
        return match quick.truncated {
            true => WholeStep::Start,
            false => WholeStep::Stop,
        };
    }
    match quick.truncated && !under_way && changed && rested {
        true => WholeStep::Start,
        false => WholeStep::Keep,
    }
}

impl Table {
    /// Whether it still describes a frame: the picture did not change since the read, and the same
    /// window is in front.
    pub fn still_holds(&self, front: Option<&Frontmost>, changed: bool) -> bool {
        let there = front.is_some_and(|front| {
            front.pid == self.pid && front.window.as_ref().map(|one| one.id) == Some(self.window)
        });
        !changed && there
    }

    /// Whether two reads of a window found the same controls in the same places, as far as both
    /// reached: one that stops at its time limit reaches now further, now less far.
    pub fn in_place(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.window == other.window
            && (self.items.iter().zip(&other.items))
                .all(|(a, b)| a.role == b.role && near(&a.rect, &b.rect))
    }

    /// This one with the controls after its own that `whole`, a read of the window that went on
    /// further, found, where the two began alike; else as it is.
    pub fn completed(mut self, whole: Option<&Self>) -> Self {
        let Some(whole) = whole.filter(|whole| {
            self.truncated && whole.items.len() > self.items.len() && whole.in_place(&self)
        }) else {
            return self;
        };
        for (item, read) in self.items.iter_mut().zip(&whole.items) {
            // The rest of the window may have more of the name, which this read did not see.
            if item.name == read.name && read.within.is_some() {
                item.within.clone_from(&read.within);
            }
        }
        self.items
            .extend_from_slice(&whole.items[self.items.len()..]);
        self.truncated = whole.truncated;
        self
    }

    /// The smallest of its controls in sight at a point of the screen.
    pub fn at(&self, point: Point) -> Option<&Element> {
        let area = |item: &&Element| item.rect.w * item.rect.h;
        self.items
            .iter()
            .filter(|item| item.rect.holds(point))
            .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    /// As the protocol has it, at most `most`: in the image pixels of a frame.
    pub fn in_image(&self, geometry: &Geometry, most: usize) -> Elements {
        let items = self.items.iter().take(most).map(|item| Element {
            rect: geometry.rect_in_image(&item.rect),
            ..item.clone()
        });
        Elements {
            items: items.collect(),
            truncated: self.truncated || self.items.len() > most,
        }
    }

    /// Its controls that bear the name `words` ([`bears`]): those in sight first.
    pub fn bearing(&self, words: &str) -> Self {
        let bearing = |item: &&Element| bears(item.name.as_deref(), item.within.as_deref(), words);
        let (mut found, hidden): (Vec<_>, Vec<_>) = self
            .items
            .iter()
            .filter(bearing)
            .cloned()
            .partition(|item| !item.out_of_sight);
        found.extend(hidden);
        let truncated = self.truncated || found.len() > MAX_LOCATED;
        found.truncate(MAX_LOCATED);
        Self {
            items: found,
            secure: Vec::new(),
            truncated,
            ..*self
        }
    }

    /// Which control is the one out of sight of this role and exact name, of several the one that
    /// `place` is on; or why none, in words.
    pub fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
    ) -> Result<usize, String> {
        let called: Vec<usize> = (0..self.items.len())
            .filter(|index| {
                let item = &self.items[*index];
                item.out_of_sight && item.role == role && item.name.as_deref() == Some(name)
            })
            .collect();
        let what = role_in_words(role);
        match called.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!(
                "no {what} called \"{name}\" is out of sight{}",
                match self.truncated {
                    true => " as far as the window was read",
                    false => "",
                }
            )),
            many => {
                let there = |index: &&usize| self.items[**index].rect.holds(place);
                let there: Vec<_> = many.iter().filter(there).collect();
                match there.as_slice() {
                    [one] => Ok(**one),
                    _ => Err(format!(
                        "{} controls out of sight are each a {what} called \"{name}\", and where \
                         this one was found there are {}",
                        many.len(),
                        there.len()
                    )),
                }
            }
        }
    }
}

/// Whether two places are the same but for a rounding.
pub fn near(a: &Rect, b: &Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)]
        .iter()
        .all(|(a, b)| (a - b).abs() <= 1.0)
}

pub fn role_in_words(role: ElementRole) -> String {
    let name = serde_json::to_value(role).expect("a role is a word");
    name.as_str().unwrap_or_default().replace('_', " ")
}

/// Whether a control called `name`, with the text `within` around it, bears the name `words` for a
/// search: every word of `words` is a word of one of the two, and one at least of `name`. The
/// core's rule (`bears` in its `locate.rs`).
pub fn bears(name: Option<&str>, within: Option<&str>, words: &str) -> bool {
    let wanted = split(words);
    wanted.iter().any(|word| has(name, word))
        && wanted
            .iter()
            .all(|word| has(name, word) || has(within, word))
}

/// Whether `word` is a word of `text`; one written without spaces (Chinese, not ASCII) may be
/// inside one of its own.
fn has(text: Option<&str>, word: &str) -> bool {
    text.is_some_and(|text| {
        split(text).iter().any(|one| one == word)
            || (!word.is_ascii() && text.to_lowercase().contains(word))
    })
}

fn split(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect()
}

/// A name without the spaces around it, cut to [`TEXT_LIMIT`]; `None` when nothing is left.
pub fn name(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(TEXT_LIMIT).collect())
}

/// A text as a control's value; `None` for one that is empty or too long to send.
pub fn value(text: &str) -> Option<String> {
    (!text.is_empty() && text.chars().count() <= TEXT_LIMIT).then(|| text.to_string())
}

/// A control no higher or no wider than this is the edge of one that was scrolled away: a browser
/// cuts what it says of its place to what still shows, half a pixel of a search box for one, and no
/// click there does what the control is for.
const SLIVER: f64 = 1.5;

/// Whether the middle of `rect` is in every one of `areas`, and there is something of it to act on.
pub fn in_sight(rect: &Rect, areas: &[Rect]) -> bool {
    rect.w.min(rect.h) > SLIVER && areas.iter().all(|area| area.holds(middle(rect)))
}

/// What a read of a window saw, for telling controls of one role and name apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Heading,
    Other,
}

#[derive(Debug, Clone)]
pub struct Node {
    /// The node it is in, one before it in the tree's order.
    pub parent: Option<usize>,
    pub role: Option<ElementRole>,
    pub kind: Kind,
    pub name: Option<String>,
    /// Its place among the table's controls.
    pub control: Option<usize>,
}

/// The controls of these roles say by their name what the others beside them are about.
const TELLING: [ElementRole; 5] = [
    ElementRole::Link,
    ElementRole::Row,
    ElementRole::Checkbox,
    ElementRole::RadioButton,
    ElementRole::Switch,
];

/// Gives each control that shares its role and name with another what tells it from those
/// (`within`): the nearest text in the smallest part of the window that holds it and none of the
/// others, or else the heading above it.
pub fn tell_apart(items: &mut [Element], nodes: &[Node]) {
    let mut alike: HashMap<(String, Option<String>), Vec<usize>> = HashMap::new();
    let mut called = Vec::new();
    for (place, node) in nodes.iter().enumerate() {
        let Some(control) = node.control else {
            continue;
        };
        let item = &items[control];
        let key = (role_in_words(item.role), item.name.clone());
        let places = alike.entry(key.clone()).or_default();
        places.push(place);
        if places.len() == 2 {
            called.push(key);
        }
    }
    if called.is_empty() {
        return;
    }
    let around = Surroundings::new(nodes);
    let mut said = Vec::new();
    for key in &called {
        let places = &alike[key];
        let mut searches: Vec<Search> = (0..places.len())
            .map(|k| Search {
                at: places[k],
                before: k.checked_sub(1).map(|k| places[k]),
                after: places.get(k + 1).copied(),
                scope: places[k],
                next: around.inside(places[k]).end,
                done: around.inside(places[k]),
                heading: false,
            })
            .collect();
        let mut words: Vec<Option<String>> = vec![None; places.len()];
        let mut open: Vec<usize> = (0..places.len()).collect();
        while !open.is_empty() {
            for k in &open {
                words[*k] = around.next(&mut searches[*k], key.1.as_deref(), items);
            }
            let mut times: HashMap<&str, usize> = HashMap::new();
            for one in words.iter().flatten() {
                *times.entry(one).or_default() += 1;
            }
            let settled: HashSet<usize> = open
                .iter()
                .copied()
                .filter(|k| words[*k].as_deref().is_none_or(|one| times[one] == 1))
                .collect();
            open.retain(|k| !settled.contains(k));
        }
        let controls = places.iter().map(|place| nodes[*place].control);
        said.extend(controls.flatten().zip(words));
    }
    for (control, words) in said {
        items[control].within = words;
    }
}

struct Search {
    at: usize,
    before: Option<usize>,
    after: Option<usize>,
    scope: usize,
    next: usize,
    done: Range<usize>,
    heading: bool,
}

struct Surroundings<'a> {
    nodes: &'a [Node],
    /// Where each node's part of the tree ends.
    ends: Vec<usize>,
}

impl<'a> Surroundings<'a> {
    fn new(nodes: &'a [Node]) -> Self {
        let mut ends: Vec<usize> = (1..=nodes.len()).collect();
        for place in (0..nodes.len()).rev() {
            if let Some(parent) = nodes[place].parent {
                ends[parent] = ends[parent].max(ends[place]);
            }
        }
        Self { nodes, ends }
    }

    /// What of a control is its own: a row holds what tells it apart, another its name.
    fn inside(&self, place: usize) -> Range<usize> {
        match self.nodes[place].role {
            Some(ElementRole::Row) => place..place,
            _ => place..self.ends[place],
        }
    }

    fn next(&self, search: &mut Search, own: Option<&str>, items: &[Element]) -> Option<String> {
        let new = |words: Option<&str>| {
            words
                .filter(|words| Some(*words) != own)
                .map(|words| words.chars().take(MAX_WITHIN).collect::<String>())
        };
        while !search.heading {
            if search.next >= self.ends[search.scope] {
                search.done = search.scope..self.ends[search.scope];
                let wider = self.nodes[search.scope].parent.filter(|parent| {
                    search.before.is_none_or(|before| before < *parent)
                        && search.after.is_none_or(|after| after >= self.ends[*parent])
                });
                if let Some(parent) = wider {
                    (search.scope, search.next) = (parent, parent);
                    continue;
                }
                search.heading = true;
                let is_heading = |place: &usize| self.nodes[*place].kind == Kind::Heading;
                let heading = (0..search.at).rev().find(is_heading)?;
                let inside = heading..self.ends[heading];
                let named = inside
                    .into_iter()
                    .find_map(|at| self.nodes[at].name.as_deref());
                return new(named);
            }
            let place = search.next;
            if search.done.contains(&place) {
                search.next = search.done.end;
                continue;
            }
            search.next = place + 1;
            let node = &self.nodes[place];
            let words = match node.role {
                None => node.name.as_deref(),
                Some(role) => {
                    // What is written on a button is its name; a row, and what the control is in,
                    // hold more.
                    if place != search.scope && role != ElementRole::Row {
                        search.next = self.ends[place];
                    }
                    let named = match node.control {
                        Some(control) => items[control].name.as_deref(),
                        None => node.name.as_deref(),
                    };
                    named.filter(|_| TELLING.contains(&role))
                }
            };
            if let Some(words) = new(words) {
                return Some(words);
            }
        }
        None
    }
}
