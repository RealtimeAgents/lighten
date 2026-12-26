//! The numbers the front window's controls go by. A model reads them in the list of controls or
//! on the picture and writes `click #12 "Pause"`; the number says which control, the name checks
//! it. A control keeps its number from frame to frame, so a number written on a frame a second
//! old still means the same control; another window in front voids them all. One that is called
//! something else since is another control for a reply made before ([`Numbers::meant`]).
//!
//! What the shell sends has no identity, only kind, name and place. A control is taken for the
//! one it was when that is clear, and gets a new number otherwise: a model whose number is gone
//! is told so and looks again, one whose number changed hands clicks the wrong control.

use std::collections::{HashMap, HashSet};

use ra_commands::{lines_in_place, lines_of, types_into};
use ra_protocol::{Element, ElementRole, Elements, Rect};

use crate::locate::{centre, no_text, takes_text};

/// How many controls that are no longer listed keep their numbers for when they come back: what
/// was scrolled away, or what a menu that lists alone hid.
const GONE: usize = 1000;
/// After this many numbers the next window's controls are counted from 1 again, once no reply
/// made with the numbers before may still come. Until then they are counted on, so that a number
/// of the window before means nothing in this one.
const COUNTED: u32 = 1000;

/// The numbers of one window's controls.
#[derive(Debug, Clone, Default)]
pub struct Numbers {
    /// The app's process and the window's number.
    window: Option<(i64, u32)>,
    /// The last number given.
    last: u32,
    /// How many tables were numbered; says when a control was seen.
    tables: u64,
    known: Vec<Numbered>,
    /// Controls a search found that the tables do not hold: they stand for something too.
    found: Vec<Numbered>,
    /// The controls no longer there, the last seen first, each with the table it was last in.
    gone: Vec<(u64, Numbered)>,
    /// Those of the newest table that were not in the one before it ([`Numbers::came`]).
    came: Vec<u32>,
    /// The last table held all there was to list; not so before a window's first.
    whole: bool,
    /// The controls that were called something else before, by number, each with the table that
    /// first had the name it has now.
    renamed: HashMap<u32, u64>,
    /// What the controls whose name was not read lately were called, by number.
    unread: HashMap<u32, String>,
}

/// What a number a reply writes stands for now ([`Numbers::meant`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Meant {
    pub element: Element,
    /// It was called something else when the reply was made.
    pub renamed: bool,
    /// The newest table does not have it: this is how it was last seen. One read may have missed it.
    pub gone: bool,
}

/// One control and its number.
#[derive(Debug, Clone, PartialEq)]
pub struct Numbered {
    pub number: u32,
    /// As it was last seen.
    pub element: Element,
}

/// A control with a name of its own in both tables, which says how the window's content moved
/// around it.
struct Anchor {
    /// The table it was last in, and its place there.
    seen: u64,
    at: [f64; 2],
    moved: [f64; 2],
}

/// Which of the old controls are which of the new, by their places in the two lists.
struct Same {
    pairs: Vec<(usize, usize)>,
    anchors: Vec<Anchor>,
}

impl Numbers {
    /// Gives the controls of `window` their numbers, in the order of `elements`; the new ones
    /// are counted on in reading order.
    pub fn assign(&mut self, window: Option<(i64, u32)>, elements: &Elements) -> &[Numbered] {
        self.turn_to(window, false);
        let before = self.tables;
        self.tables += 1;
        let listed = self.known.len();
        let searched = listed + self.found.len();
        let old = self.everything(before);
        let new = &elements.items;
        let mut same = matches(&old, new, Some(before));
        add_renamed(&old[..listed], new, &mut same.pairs);
        for &(o, n) in &same.pairs {
            let Numbered { number, element } = &old[o].1;
            let was = element.name.clone().or_else(|| self.unread.remove(number));
            match (was, &new[n].name) {
                (Some(was), None) => {
                    self.unread.insert(*number, was);
                }
                (Some(was), Some(name)) if was != *name => {
                    self.renamed.insert(*number, self.tables);
                }
                _ => {}
            }
        }
        self.known = self.number(&old, new, &same.pairs);

        let mut left = vec![true; old.len()];
        let mut stayed = vec![false; new.len()];
        for &(o, n) in &same.pairs {
            left[o] = false;
            stayed[n] = o < searched;
        }
        let whole = std::mem::replace(&mut self.whole, !elements.truncated);
        self.came = (self.known.iter().zip(stayed))
            .filter(|(_, stayed)| whole && !stayed)
            .map(|(one, _)| one.number)
            .collect();
        self.found.clear();
        self.gone.clear();
        for (o, (seen, mut control)) in old.into_iter().enumerate() {
            if !left[o] {
                continue;
            }
            // What a search found stays found while it is known how the content moved.
            if (listed..searched).contains(&o)
                && let Some(moved) = same.moved(seen, &control.element.rect)
            {
                control.element.rect.x += moved[0];
                control.element.rect.y += moved[1];
                self.found.push(control);
            } else if self.gone.len() < GONE {
                self.gone.push((seen, control));
            }
        }
        &self.known
    }

    /// The window in front is `window`; with `awaited`, a reply made with the numbers so far may
    /// still come.
    fn turn_to(&mut self, window: Option<(i64, u32)>, awaited: bool) {
        if window == self.window {
            return;
        }
        self.window = window;
        self.known.clear();
        self.found.clear();
        self.gone.clear();
        self.renamed.clear();
        self.unread.clear();
        self.whole = false;
        if self.last > COUNTED && !awaited {
            self.last = 0;
        }
    }

    /// The numbers go on with a new frame's controls; `None` when they could not be read, and then
    /// each number still stands for what it did while the window is the same. While a reply made
    /// with the numbers so far is `awaited`, none of them is given again.
    pub fn follow(
        &mut self,
        window: Option<(i64, u32)>,
        elements: Option<&Elements>,
        awaited: bool,
    ) {
        self.turn_to(window, awaited);
        self.came.clear();
        if let Some(elements) = elements {
            self.assign(window, elements);
        }
    }

    /// The time the numbers are at: a reply made from them as they are goes by it.
    pub fn now(&self) -> u64 {
        self.tables
    }

    /// Numbers for what a search of the window found, in its order: a control that has one keeps
    /// it. They stand for these controls until the window changes, beside those of the tables.
    pub fn found(&mut self, elements: &[Element]) -> Vec<Numbered> {
        let old = self.everything(self.tables);
        let same = matches(&old, elements, None);
        let numbered = self.number(&old, elements, &same.pairs);
        for one in &numbered {
            if !self.known.iter().any(|known| known.number == one.number) {
                self.found.retain(|found| found.number != one.number);
                self.gone.retain(|(_, gone)| gone.number != one.number);
                self.found.push(one.clone());
            }
        }
        numbered
    }

    /// Every control with a number, each with the table it was last in: those listed, those a
    /// search found (both at `now`), and those that are gone.
    fn everything(&self, now: u64) -> Vec<(u64, Numbered)> {
        let there = self.known.iter().chain(&self.found);
        there
            .map(|one| (now, one.clone()))
            .chain(self.gone.iter().cloned())
            .collect()
    }

    /// `new` with the numbers of the old controls they are, and new numbers for the others.
    fn number(
        &mut self,
        old: &[(u64, Numbered)],
        new: &[Element],
        same: &[(usize, usize)],
    ) -> Vec<Numbered> {
        let mut numbers: Vec<Option<u32>> = vec![None; new.len()];
        for &(o, n) in same {
            numbers[n] = Some(old[o].1.number);
        }
        let mut others: Vec<usize> = (0..new.len()).filter(|n| numbers[*n].is_none()).collect();
        others.sort_by(|a, b| reading_order(&new[*a], &new[*b]));
        for n in others {
            self.last += 1;
            numbers[n] = Some(self.last);
        }
        let with = |(number, element): (Option<u32>, &Element)| Numbered {
            number: number.expect("each has its number"),
            element: element.clone(),
        };
        numbers.into_iter().zip(new).map(with).collect()
    }

    /// The controls that came into the window with its newest table: none with its first one, nor
    /// where the table before was cut short.
    pub(crate) fn came(&self) -> impl Iterator<Item = &Numbered> {
        self.known
            .iter()
            .filter(|one| self.came.contains(&one.number))
    }

    /// The controls as they were last given, in the same order.
    pub fn known(&self) -> &[Numbered] {
        &self.known
    }

    /// The control `number` stands for, as it was last seen.
    pub fn find(&self, number: u32) -> Option<&Element> {
        let mut there = self.known.iter().chain(&self.found);
        there
            .find(|known| known.number == number)
            .map(|known| &known.element)
    }

    /// The number of `control`, when it is still as it was last seen.
    pub(crate) fn number_of(&self, control: &Element) -> Option<u32> {
        let mut there = self.known.iter().chain(&self.found);
        there
            .find(|known| known.element == *control)
            .map(|known| known.number)
    }

    /// How many controls of this kind are called `name`, as far as they are known.
    pub(crate) fn called(&self, role: ElementRole, name: &str) -> usize {
        self.known
            .iter()
            .chain(&self.found)
            .filter(|one| one.element.role == role && one.element.name.as_deref() == Some(name))
            .count()
    }

    /// The control `number` stands for in a reply made at the time `then` ([`Numbers::now`]).
    pub fn meant(&self, number: u32, then: u64) -> Option<Meant> {
        let there = self.find(number);
        let mut gone = self.gone.iter().map(|(_, one)| one);
        let was = || Some(&gone.find(|one| one.number == number)?.element);
        Some(Meant {
            element: there.or_else(was)?.clone(),
            renamed: self.renamed.get(&number).is_some_and(|at| *at > then),
            gone: there.is_none(),
        })
    }

    /// The lines to run for a line as the model wrote it: of `type #5 "Search" TEXT` a click on the
    /// control and the text, which takes the place of what a box of one line holds. In a text of
    /// many lines it goes where the click puts the caret.
    pub fn lines_of(&self, line: &str) -> Vec<String> {
        let control = types_into(line).and_then(|number| self.find(number));
        match control.is_some_and(holds_a_line) {
            true => lines_in_place(line),
            false => lines_of(line),
        }
    }

    /// Why the line `type #5 "Search" TEXT` types nothing: the control its number stands for
    /// takes no text. `None` for any other line, and for a number that stands for nothing, whose
    /// click says so.
    pub fn no_text(&self, line: &str) -> Option<String> {
        let number = types_into(line)?;
        no_text(number, self.find(number)?)
    }
}

/// Whether it is a box of one line with a text in it.
fn holds_a_line(control: &Element) -> bool {
    use ElementRole::{ComboBox, SearchField, Stepper, TextField};
    matches!(control.role, TextField | SearchField | ComboBox | Stepper)
        && control.value.as_ref().is_some_and(|text| !text.is_empty())
}

/// Top to bottom in bands of 8 pixels, each band left to right.
pub(crate) fn reading_order(a: &Element, b: &Element) -> std::cmp::Ordering {
    let ([ax, ay], [bx, by]) = (centre(&a.rect), centre(&b.rect));
    let band = |y: f64| (y / 8.0).floor();
    band(ay).total_cmp(&band(by)).then(ax.total_cmp(&bx))
}

impl Same {
    /// How the content around `rect`, where a control of table `seen` was, has moved since: as
    /// the nearest anchor of that table.
    fn moved(&self, seen: u64, rect: &Rect) -> Option<[f64; 2]> {
        let was = centre(rect);
        self.anchors
            .iter()
            .filter(|anchor| anchor.seen == seen)
            .min_by(|a, b| distance(a.at, was).total_cmp(&distance(b.at, was)))
            .map(|anchor| anchor.moved)
    }
}

/// The controls that are called the same: their places in the old table and in the new one.
type Alike = [Vec<usize>; 2];

/// Which of the `old` controls, each with the table it was last in, are which of the `new`, by
/// kind, name, the text around it and place. Of a control of table `last` that is one of several
/// alike, and with nothing else to go by, the nearest is taken.
fn matches(old: &[(u64, Numbered)], new: &[Element], last: Option<u64>) -> Same {
    let mut alike: HashMap<(u8, Option<&str>), Alike> = HashMap::new();
    let mut apart: HashMap<(u8, Option<&str>, &str), Alike> = HashMap::new();
    let olds = old.iter().map(|(_, known)| &known.element);
    for (side, all) in [olds.collect::<Vec<_>>(), new.iter().collect()]
        .into_iter()
        .enumerate()
    {
        for (k, control) in all.into_iter().enumerate() {
            let (role, name) = (control.role as u8, control.name.as_deref());
            alike.entry((role, name)).or_default()[side].push(k);
            if let Some(within) = control.within.as_deref() {
                apart.entry((role, name, within)).or_default()[side].push(k);
            }
        }
    }

    let mut same = Same {
        pairs: Vec::new(),
        anchors: Vec::new(),
    };
    let mut pair = |o: usize, n: usize| {
        let (seen, known) = &old[o];
        let (at, now) = (centre(&known.element.rect), centre(&new[n].rect));
        same.pairs.push((o, n));
        same.anchors.push(Anchor {
            seen: *seen,
            at,
            moved: [now[0] - at[0], now[1] - at[1]],
        });
    };
    // The only one of its kind and name is the same control wherever it is.
    alike.retain(|(_, name), [olds, news]| {
        let ([o], [n], Some(_)) = (&olds[..], &news[..], name) else {
            return !olds.is_empty() && !news.is_empty();
        };
        pair(*o, *n);
        false
    });
    // And so is, of several, the only one with this text around it: the button of April's row,
    // once the rows are sorted another way.
    for ((role, name, _), [olds, news]) in apart {
        if let ([o], [n]) = (&olds[..], &news[..])
            && let Some([olds, news]) = alike.get_mut(&(role, name))
        {
            pair(*o, *n);
            olds.retain(|other| other != o);
            news.retain(|other| other != n);
        }
    }

    // Among equals each is looked for where the content around it moved to.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for ((_, name), [olds, news]) in &alike {
        for &o in olds {
            let (seen, known) = &old[o];
            let was = known.element.rect;
            let moved = same.moved(*seen, &was);
            let [dx, dy] = moved.unwrap_or_default();
            let expected = Rect {
                x: was.x + dx,
                y: was.y + dy,
                ..was
            };
            // One out of sight was far from all that is listed: the nearest says nothing of it.
            let anywhere = moved.is_none()
                && name.is_some()
                && Some(*seen) == last
                && !known.element.out_of_sight;
            for &n in news {
                let now = new[n].rect;
                if anywhere || same_place(&expected, &now) {
                    pairs.push((distance(centre(&expected), centre(&now)), o, n));
                }
            }
        }
    }
    same.pairs.extend(nearest(pairs));
    let texts = by_their_text(old, new, &same.pairs, last);
    same.pairs.extend(texts);
    same
}

/// Of the boxes without a name that are in none of the `pairs`, those that alone of their kind hold
/// their text, in table `last` and in the new one: what is in a panel that grows open is somewhere
/// else, and larger, with each table.
fn by_their_text(
    old: &[(u64, Numbered)],
    new: &[Element],
    pairs: &[(usize, usize)],
    last: Option<u64>,
) -> Vec<(usize, usize)> {
    let text = |one: &Element| {
        let holds = one.value.as_ref().is_some_and(|text| !text.is_empty());
        holds && one.name.is_none() && takes_text(one)
    };
    let mut holding: HashMap<(u8, &Option<String>), Alike> = HashMap::new();
    for (o, (seen, known)) in old.iter().enumerate() {
        let one = &known.element;
        if text(one) && Some(*seen) == last && pairs.iter().all(|(paired, _)| *paired != o) {
            holding.entry((one.role as u8, &one.value)).or_default()[0].push(o);
        }
    }
    for (n, one) in new.iter().enumerate() {
        if text(one) && pairs.iter().all(|(_, paired)| *paired != n) {
            holding.entry((one.role as u8, &one.value)).or_default()[1].push(n);
        }
    }
    let alone = |[olds, news]: Alike| match (&olds[..], &news[..]) {
        ([o], [n]) => Some((*o, *n)),
        _ => None,
    };
    holding.into_values().filter_map(alone).collect()
}

/// Which of the controls of one table are which of a later one of the same window, by their places
/// in the two; what is in no pair went or came.
pub(crate) fn same(before: &Elements, now: &Elements) -> Vec<(usize, usize)> {
    let old = before.items.iter().map(|element| {
        let element = element.clone();
        (0, Numbered { number: 0, element })
    });
    let old: Vec<_> = old.collect();
    let mut same = matches(&old, &now.items, Some(0)).pairs;
    add_renamed(&old, &now.items, &mut same);
    same
}

/// Adds to `same` the controls whose name changed in place. When much of the window did, it
/// shows another page, and none is what it was.
fn add_renamed(old: &[(u64, Numbered)], new: &[Element], same: &mut Vec<(usize, usize)>) {
    let olds: HashSet<usize> = same.iter().map(|(o, _)| *o).collect();
    let news: HashSet<usize> = same.iter().map(|(_, n)| *n).collect();
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (n, now) in new.iter().enumerate().filter(|(n, _)| !news.contains(n)) {
        for (o, (_, was)) in old.iter().enumerate().filter(|(o, _)| !olds.contains(o)) {
            let was = &was.element;
            if was.role == now.role && same_place(&was.rect, &now.rect) {
                pairs.push((distance(centre(&was.rect), centre(&now.rect)), o, n));
            }
        }
    }
    let renamed = nearest(pairs);
    if renamed.len() <= 2 || renamed.len() * 4 <= new.len() {
        same.extend(renamed);
    }
}

/// The pairs, the nearest first, each control once.
fn nearest(mut pairs: Vec<(f64, usize, usize)>) -> Vec<(usize, usize)> {
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let (mut olds, mut news) = (HashSet::new(), HashSet::new());
    pairs.retain(|(_, o, n)| {
        let free = !olds.contains(o) && !news.contains(n);
        if free {
            olds.insert(*o);
            news.insert(*n);
        }
        free
    });
    pairs.into_iter().map(|(_, o, n)| (o, n)).collect()
}

/// Whether the two overlap by half or more of the larger.
fn same_place(a: &Rect, b: &Rect) -> bool {
    let shared = |a: f64, a_size: f64, b: f64, b_size: f64| {
        ((a + a_size).min(b + b_size) - a.max(b)).max(0.0)
    };
    let both = shared(a.x, a.w, b.x, b.w) * shared(a.y, a.h, b.y, b.h);
    both > 0.0 && both * 2.0 >= (a.w * a.h).max(b.w * b.h)
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
