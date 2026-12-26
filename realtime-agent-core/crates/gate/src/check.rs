//! The checks of an action against itself, the frames and the user's settings.

use std::sync::Arc;

use ra_protocol::keys::{switches_app, to_computer};
use ra_protocol::{
    Act, Action, AllowedApps, Changed, Check, Element, Evidence, Geometry, Micros, Platform, Point,
    Reason, Rect, Times, is_line_end,
};

use crate::picture::{Picture, SLID, changed_around, fate, moved};
use crate::unagreed::{has_return, pressed};
use crate::{FrameNote, Gate, Known, SHOWN_US, beyond, the_one};

/// How many of the frames an agent sent its last commands on are looked at for how a place looked
/// before a menu lay there ([`Gate::still_there`]).
const LOOKS_BACK: usize = 3;
/// How many pictures are kept as they were decoded, the last ones looked at: a click's basis frame and
/// the newest one are compared several times before it goes, and each decoding takes milliseconds.
const KEPT_DECODED: usize = 3;

/// The points an action lands on, in its basis frame's image pixels.
pub(crate) fn points(action: &Action) -> Vec<Point> {
    match action {
        Action::Click { at, .. }
        | Action::MouseDown { at, .. }
        | Action::MouseUp { at, .. }
        | Action::Scroll { at, .. } => at.iter().copied().collect(),
        Action::Move { to } => vec![*to],
        Action::Drag { from, to, .. } => from.iter().chain([to]).copied().collect(),
        _ => Vec::new(),
    }
}

/// Whether the action is meant to the pixel, as a selection or a slider's way is: what slid a
/// little under it is not where it was.
fn drags(action: &Action) -> bool {
    matches!(action, Action::Drag { .. })
}

/// Whether `later`, a frame noted after `basis`, changed the screen inside `area` of the basis
/// frame's image, other than within the `busy` areas.
pub(crate) fn reaches(later: &FrameNote, basis: &FrameNote, area: &Rect, busy: &[Rect]) -> bool {
    match &later.changed {
        // Its rectangles are in another image's pixels and cannot be compared.
        _ if later.geometry != basis.geometry => true,
        Changed::Everything {} => true,
        Changed::Rects { rects } => rects.iter().any(|c| {
            area.x < c.x + c.w
                && c.x < area.x + area.w
                && area.y < c.y + c.h
                && c.y < area.y + area.h
                && beyond(c, busy)
        }),
        Changed::Nothing {} => false,
    }
}

/// The reply an act came from, whether it is bound to the others of it or stands apart.
pub(crate) fn reply_of(act: &Act) -> Option<&String> {
    act.apart_from.as_ref().or(act.reply_id.as_ref())
}

/// Whether the act goes to the keyboard's focus, wherever that is by then: text and keys. What is
/// done at the pointer without a point was decided on what the basis frame shows there, and a
/// policy's decision holds for the window it was made on. One that is done though its place has
/// changed is for what an `open` before it opens all the same.
pub(crate) fn to_focus(act: &Act) -> bool {
    act.guard.is_none()
        && !matches!(act.check, Check::Regions { .. })
        && matches!(
            act.action,
            Action::Type { .. }
                | Action::Key { .. }
                | Action::KeyDown { .. }
                | Action::KeyUp { .. }
                | Action::HoldKey { .. }
        )
}

fn types(action: &Action) -> bool {
    matches!(action, Action::Type { .. })
}

/// Whether a Return is the first thing it does.
fn presses(action: &Action) -> bool {
    match action {
        Action::Type { text } => text.starts_with(is_line_end),
        action => has_return(action),
    }
}

/// The window in front, whatever its title has become: its app's process and its number. A front
/// app whose window is not known is no window to compare: two unknowns are not the same one.
pub(crate) fn window(frame: &FrameNote) -> Option<(i64, u32)> {
    let frontmost = frame.frontmost.as_ref()?;
    Some((frontmost.pid, frontmost.window.as_ref()?.id))
}

/// How far the control at `at` that the act is meant for has slid from `basis` to `newest`, right and
/// down, and none while the point is still on it. An error when it has gone further than a menu that
/// opens moves it, or when a control that stood beside it is at the point now. `None` where the
/// controls do not say.
fn went(
    act: &Act,
    basis: &FrameNote,
    newest: &FrameNote,
    at: Point,
) -> Option<Result<Point, String>> {
    (window(basis) == window(newest)).then_some(())?;
    let (was, is) = (basis.elements.as_ref()?, newest.elements.as_ref()?);
    let meant = was.at(at).filter(|control| control.name.is_some())?;
    let is_it = |one: &Element| one.role == meant.role && one.name == meant.name;
    if act.control.as_ref().is_some_and(|control| !is_it(control)) {
        return None;
    }
    the_one(was, meant)?;
    let there = is.at(at).filter(|there| !is_it(there));
    let beside = there.filter(|there| the_one(was, there).is_some_and(|it| !it.rect.holds(at)));
    let name = meant.name.as_deref().unwrap_or_default();
    let instead = |there: &Element| {
        let other = there.name.as_deref().unwrap_or_default();
        format!("\"{other}\" is there now, and not \"{name}\"")
    };
    match the_one(is, meant).filter(|now| !now.out_of_sight) {
        Some(now) if now.rect.holds(at) && beside.is_none() => Some(Ok([0.0; 2])),
        Some(now) => {
            let by = [now.rect.x - meant.rect.x, now.rect.y - meant.rect.y];
            let [x, y] = [at[0] + by[0], at[1] + by[1]];
            // Where the click would go another may lie over it, the neighbour that came there.
            let slid =
                by.iter().all(|by| by.abs() <= SLID as f64) && is.at([x, y]).is_some_and(is_it);
            Some(match (slid, beside) {
                (true, _) => Ok(by),
                (false, Some(there)) => Err(instead(there)),
                (false, None) => Err(format!("\"{name}\" is at {x:.0},{y:.0} now")),
            })
        }
        None => beside.map(|there| Err(instead(there))),
    }
}

impl Gate {
    /// The app an action that passed its checks is meant for, by its process, and for keys and text
    /// the window they go to: the one in front on the newest frame, where the checks looked at it.
    /// None while the screen has not come to rest after an earlier action of the same reply: a
    /// shortcut or a click may itself bring up the window that what follows is for, and the newest
    /// frame may be from before. A Return that the reply typed nothing for is kept from such a
    /// window all the same: it would press a button there. After an `open` the checks have seen its
    /// app in front.
    pub(crate) fn meant_for(&self, act: &Act) -> (Option<i64>, Option<u32>) {
        match (&act.action, &act.check) {
            // Letting go of a key types nothing, and kept from it the key would stay down.
            (
                Action::Type { .. }
                | Action::Key { .. }
                | Action::KeyDown { .. }
                | Action::HoldKey { .. },
                Check::Auto {} | Check::Focus {},
            ) if !to_computer(&act.action) => {
                let brings = self.watches.iter().any(|watch| {
                    self.known.get(&watch.action_id).is_some_and(|earlier| {
                        reply_of(&earlier.act).is_some()
                            && reply_of(&earlier.act) == reply_of(act)
                            && !matches!(earlier.act.action, Action::Open { .. })
                    })
                });
                let typed = |(id, _): &(String, Micros)| types(&self.known[id].act.action);
                let presses = presses(&act.action) && !self.earlier_of(act).any(typed);
                let newest = self.frames.back().filter(|_| !brings || presses);
                newest.and_then(window).unzip()
            }
            // The app a policy works in is in front, but a window of another may be over it.
            (Action::Click { .. } | Action::MouseDown { .. } | Action::Drag { .. }, _)
                if let Some(guard) = &act.guard =>
            {
                (guard.process, None)
            }
            _ => (act.target_pid, None),
        }
    }

    /// Runs the checks in the order of their reasons: `Invalid` for the action's form,
    /// `FrameUnknown`, `Invalid` for a point outside the basis frame, `LayoutChanged`, also for
    /// another display than is looked at or has the window in front, `CaptureStalled`, `AppNotAllowed`, `StaleTarget`, `NotInFront`, and with a guard
    /// `Expired`, `NotInFront` for the policy's app, `StaleTarget` for the front window,
    /// `EvidenceChanged`. `after_open` is the
    /// `open` the act follows ([`crate::Known::after_open`]): it goes to what that opened, and
    /// what is in front counts only once the open is over. `asked_us` is how long the user
    /// has been asked about the action so far. With `before_us`, only the frames captured
    /// before then count, the basis frame always. Returns the basis frame's geometry, or the
    /// first reason that fails with a sentence for the receipt's detail.
    pub(crate) fn check(
        &self,
        act: &Act,
        after_open: Option<&str>,
        now: Micros,
        asked_us: Micros,
        before_us: Option<Micros>,
    ) -> Result<Geometry, (Reason, String)> {
        // The forms an open's target takes. Which app, folder or file it names is the shell's
        // to find; what is refused here is anything that would make it more than an open: a
        // link of another scheme (`file:`, `javascript:`, a settings pane), a path the shell
        // would read against a directory nobody chose, a second line.
        let path_here = |target: &str| {
            self.platform == Platform::Windows && ra_protocol::is_windows_path(target)
        };
        let open_form = |target: &str| {
            let scheme = target
                .split_once(':')
                .map(|(scheme, _)| scheme)
                .filter(|scheme| {
                    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                        && scheme
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
                });
            !target.trim().is_empty()
                && !target.chars().any(char::is_control)
                && match scheme {
                    _ if path_here(target) => true,
                    Some(scheme) => {
                        let host = target[scheme.len() + 1..]
                            .strip_prefix("//")
                            .and_then(|rest| rest.split(['/', '?', '#']).next());
                        (scheme.eq_ignore_ascii_case("http")
                            || scheme.eq_ignore_ascii_case("https"))
                            && host.is_some_and(|host| !host.is_empty())
                    }
                    None => {
                        target.starts_with('/')
                            || target == "~"
                            || target.starts_with("~/")
                            || !target.contains('/')
                    }
                }
        };
        let malformed = match &act.action {
            Action::Click { count, .. } if !(1..=3).contains(count) => {
                Some("a click's count is 1 to 3")
            }
            Action::Key { repeat, .. } if !(1..=100).contains(repeat) => {
                Some("a key is pressed 1 to 100 times")
            }
            Action::Key { keys, .. }
            | Action::KeyDown { keys }
            | Action::KeyUp { keys }
            | Action::HoldKey { keys, .. }
                if keys.is_empty() =>
            {
                Some("a key action names at least one key")
            }
            Action::HoldKey {
                duration_ms: ms, ..
            }
            | Action::Wait { ms }
                if *ms > 30_000 =>
            {
                Some("an action lasts 30 s at most")
            }
            Action::Open { target, .. } if !open_form(target) => Some(
                "open takes an app's name or bundle id, a path that starts with / or ~/, or an \
                 http or https URL",
            ),
            // The app is found as an app target is: by a name, not by a path or a link.
            Action::Open {
                target,
                app: Some(app),
                ..
            } if !open_form(app)
                || app.contains('/')
                || app.starts_with('~')
                || path_here(app)
                || !(target.starts_with(['/', '~'])
                    || target.contains("://")
                    || path_here(target)) =>
            {
                Some(
                    "open names an app, by its name or bundle id, only to open a path or a URL in it",
                )
            }
            _ => None,
        };
        if let Some(problem) = malformed {
            return Err((Reason::Invalid, problem.to_owned()));
        }
        if let (Some(_), Action::HoldKey { duration_ms, .. }) = (&act.guard, &act.action)
            && *duration_ms > self.settings.policy_hold_ms
        {
            let detail = format!(
                "a policy holds keys at most {} ms",
                self.settings.policy_hold_ms
            );
            return Err((Reason::Invalid, detail));
        }

        let basis_id = act.basis_frame;
        // Letting go needs nothing of the screen: refused for a frame gone from the history,
        // another layout or a capture that stopped, it would leave down what it lets go of.
        if matches!(act.action, Action::ReleaseAll {})
            && let Some(frame) = self
                .frames
                .iter()
                .find(|frame| frame.frame_id == basis_id)
                .or(self.frames.back())
        {
            return Ok(frame.geometry);
        }
        let Some(index) = self.frames.iter().position(|f| f.frame_id == basis_id) else {
            let detail = format!("frame {basis_id} is not in the history");
            return Err((Reason::FrameUnknown, detail));
        };
        let basis = &self.frames[index];
        let end = before_us.map_or(self.frames.len(), |before_us| {
            self.frames
                .iter()
                .rposition(|frame| frame.captured_us < before_us)
                .map_or(index, |last| last.max(index))
                + 1
        });

        let points = points(&act.action);
        let [width, height] = basis.geometry.image.map(f64::from);
        let outside = |[x, y]: &&Point| !(0.0..width).contains(x) || !(0.0..height).contains(y);
        if let Some([x, y]) = points.iter().find(outside) {
            let detail = format!("{x},{y} is outside frame {basis_id}'s {width}x{height} image");
            return Err((Reason::Invalid, detail));
        }

        if basis.geometry.layout != self.layout {
            let detail = format!("the display layout changed after frame {basis_id}");
            return Err((Reason::LayoutChanged, detail));
        }
        let display = basis.geometry.display;
        // A key that is let go of types nothing, and refused it would stay down.
        let elsewhere = match &act.action {
            Action::KeyUp { .. } => None,
            _ if self.display.is_some_and(|now| now != display) => Some(format!(
                "frame {basis_id} shows a display that is looked at no more"
            )),
            Action::Type { .. }
            | Action::Key { .. }
            | Action::KeyDown { .. }
            | Action::HoldKey { .. }
                if !to_computer(&act.action)
                    && self.front.is_some_and(|front| front != display) =>
            {
                Some(format!(
                    "the window in front is on another display than frame {basis_id} shows"
                ))
            }
            _ => None,
        };
        if let Some(detail) = elsewhere {
            return Err((Reason::LayoutChanged, detail));
        }

        let newest = &self.frames[end - 1];
        let age_us = now.saturating_sub(newest.captured_us);
        if !matches!(act.check, Check::Skip {}) && !self.is_fresh(newest, now) {
            let detail = format!("the newest frame is {} ms old", age_us / 1000);
            return Err((Reason::CaptureStalled, detail));
        }

        // An open lands on the app it opens. Only the shell can tell which app a name, a path or
        // a link opens, so with a list of allowed apps an open names one of them exactly.
        if let (Action::Open { target, .. }, AllowedApps::Only { apps }) =
            (&act.action, &self.allowed_apps)
            && !apps.contains(target)
        {
            let detail = format!(
                "with a list of allowed apps, open takes one of their bundle ids: {}",
                apps.join(" ")
            );
            return Err((Reason::AppNotAllowed, detail));
        }

        // A wait and a release land on no app, and where text after an open lands is not known yet.
        let opening = after_open.is_some_and(|open| !self.over(open));
        if !opening
            && !matches!(
                act.action,
                Action::Wait { .. } | Action::ReleaseAll {} | Action::Open { .. }
            )
            && let AllowedApps::Only { apps } = &self.allowed_apps
        {
            let bundle_id = newest
                .frontmost
                .as_ref()
                .and_then(|frontmost| frontmost.bundle_id.as_ref());
            if !bundle_id.is_some_and(|bundle_id| apps.contains(bundle_id)) {
                let detail = match &newest.frontmost {
                    Some(frontmost) => format!("{} is not an allowed app", frontmost.app),
                    None => "the frontmost app is not known".to_owned(),
                };
                return Err((Reason::AppNotAllowed, detail));
            }
        }

        // What must be unchanged since the basis frame: these rectangles of it, each with the
        // point whose picture decides when a change reaches it, and whether the frontmost
        // window too.
        let at_points = || {
            points
                .iter()
                .map(|point| (self.near(point), Some(*point)))
                .collect()
        };
        let (regions, focus): (Vec<(Rect, Option<Point>)>, bool) = match (&act.check, &act.action) {
            (Check::Skip {}, _) => (Vec::new(), false),
            (Check::Auto {} | Check::Focus {}, key) if to_computer(key) => (Vec::new(), false),
            (Check::Focus {}, _) => (Vec::new(), true),
            (Check::Regions { rects }, _) => (rects.iter().map(|r| (*r, None)).collect(), false),
            (
                Check::Auto {},
                Action::Click { at, .. }
                | Action::MouseDown { at, .. }
                | Action::MouseUp { at, .. },
            ) => (at_points(), at.is_none()),
            // A scroll moves whatever is under its point by an amount: a page that is still
            // drawing there is still the page to scroll.
            (Check::Auto {}, Action::Scroll { at, .. }) => (Vec::new(), at.is_none()),
            (Check::Auto {}, Action::Drag { from, .. }) => (at_points(), from.is_none()),
            (
                Check::Auto {},
                Action::Type { .. }
                | Action::Key { .. }
                | Action::KeyDown { .. }
                | Action::KeyUp { .. }
                | Action::HoldKey { .. }
                | Action::Reveal { .. },
            ) => (Vec::new(), true),
            (
                Check::Auto {},
                Action::Move { .. }
                | Action::Wait { .. }
                | Action::ReleaseAll {}
                | Action::Open { .. },
            ) => (Vec::new(), false),
        };

        // Where the screen was changing by itself before the model looked (a spinner, a video, a
        // page animating in a window behind the one in front), any two frames differ, so a change
        // only there says nothing about the target. Counted, it refuses an action beside such an
        // area every time the model sends it again: clicks on Excel's row headers, say, a few
        // pixels inside its window, beside a page animating behind it.
        let busy = self.busy_by_itself(basis.captured_us);

        // A shell's change rectangles cover more than what changed: a covered window that
        // redraws counts, and nearby ones are merged into wide bands. So where a change reaches
        // a point, the pictures of the basis frame and the newest one decide. Read at most once,
        // and only when a change reached a point.
        let mut read = None;
        for (region, point) in &regions {
            let Some(later) = self
                .frames
                .range(index + 1..end)
                .find(|later| reaches(later, basis, region, &busy))
            else {
                continue;
            };
            let compared = point.and_then(|point| {
                let (before, after) = read
                    .get_or_insert_with(|| self.pictures(basis, newest))
                    .as_ref()?;
                Some((point, changed_around(before, after, point)))
            });
            let detail = match compared {
                Some((_, None)) => continue,
                Some((at, Some(different))) => {
                    let [x, y] = at;
                    let differ = format!(
                        "{different} pixels around {x},{y} differ between frame {basis_id} and \
                         frame {}",
                        newest.frame_id
                    );
                    if self.too_early(act, now) {
                        return Err((Reason::StaleTarget, differ));
                    }
                    let pictures = read.as_ref().and_then(Option::as_ref);
                    let (before, after) = pictures.expect("they were just compared");
                    if self.still_there(act, asked_us > 0, [basis, newest], [before, after], at) {
                        continue;
                    }
                    let in_place = drags(&act.action);
                    // A policy reads no words, and may be refused many times a second.
                    match (act.guard.is_none()).then(|| moved(before, after, at, in_place)) {
                        None => differ,
                        Some(Some([right, down])) => {
                            let x = if right < 0 { "left" } else { "right" };
                            let y = if down < 0 { "up" } else { "down" };
                            format!(
                                "{differ}: what was there is now about {} px further {x} and {} \
                                 px further {y}",
                                right.abs(),
                                down.abs()
                            )
                        }
                        Some(None) => format!(
                            "{differ}: that says nothing against your coordinates, so if the \
                             target is still in its place, write the same ones again"
                        ),
                    }
                }
                None => format!(
                    "the target changed in frame {}, after frame {basis_id}",
                    later.frame_id
                ),
            };
            return Err((Reason::StaleTarget, detail));
        }

        if act.guard.is_none()
            && matches!(act.check, Check::Auto {})
            && pressed(&act.action).is_some()
            && let Some(at) = points.first()
            && let Some(Err(detail)) = went(act, basis, newest, *at)
        {
            return Err((Reason::StaleTarget, detail));
        }

        if let Some(open) = after_open {
            if !opening && !to_computer(&act.action) {
                self.in_what_opened(open, newest)
                    .map_err(|detail| (Reason::NotInFront, detail))?;
            }
        } else if focus
            && (window(basis).is_none() || window(basis) != window(newest))
            && !(to_focus(act) && self.brought(act, basis, end))
        {
            let detail = format!("the frontmost window is not the one of frame {basis_id}");
            return Err((Reason::StaleTarget, detail));
        }

        let Some(guard) = &act.guard else {
            return Ok(basis.geometry);
        };
        let aged_us = now.saturating_sub(asked_us);
        if aged_us > guard.expires_us {
            let over_ms = (aged_us - guard.expires_us) / 1000;
            let detail = format!("the decision ran out {over_ms} ms ago");
            return Err((Reason::Expired, detail));
        }
        // A policy decides on the newest frame, which may show another app already. Letting go of
        // a key types nothing there.
        if let Some(process) = guard.process
            && !matches!(act.action, Action::KeyUp { .. })
            && newest.frontmost.as_ref().map(|front| front.pid) != Some(process)
        {
            let detail = match &newest.frontmost {
                Some(front) => {
                    format!("{} is in front, not the app the policy works in", front.app)
                }
                None => "no app is in front".to_owned(),
            };
            return Err((Reason::NotInFront, detail));
        }
        if window(basis).is_none() || window(basis) != window(newest) {
            let detail = format!("the frontmost window is not the one of frame {basis_id}");
            return Err((Reason::StaleTarget, detail));
        }
        for evidence in &guard.evidence {
            match evidence {
                // Strict: a change only where the screen was changing by itself counts too.
                // With the borrowed pointer at the target, the frames since it moved are left
                // out only for what lies at the target, which its arrival may change: what
                // the decision rested on elsewhere is checked on every frame there is.
                Evidence::Unchanged { rect } => {
                    let at_target = points.iter().map(|at| self.near(at)).any(|near| {
                        near.x < rect.x + rect.w
                            && rect.x < near.x + near.w
                            && near.y < rect.y + rect.h
                            && rect.y < near.y + near.h
                    });
                    let until = if at_target { end } else { self.frames.len() };
                    if let Some(later) = self
                        .frames
                        .range(index + 1..until)
                        .find(|later| reaches(later, basis, rect, &[]))
                    {
                        let detail = format!(
                            "frame {} changed the area {},{} {}x{} the decision rested on",
                            later.frame_id, rect.x, rect.y, rect.w, rect.h
                        );
                        return Err((Reason::EvidenceChanged, detail));
                    }
                }
                Evidence::Control {
                    role,
                    name,
                    value,
                    enabled,
                    rect,
                } => {
                    let found: Vec<_> = newest
                        .elements
                        .iter()
                        .flat_map(|elements| &elements.items)
                        .filter(|element| {
                            element.role == *role && element.name.as_deref() == Some(name)
                        })
                        .collect();
                    let holds = matches!(found.as_slice(), [element]
                        if element.value == *value && element.enabled == *enabled);
                    // A button of the same look in its old place leaves no pixel changed there.
                    let moved = holds
                        && rect.is_some_and(|saw| {
                            let (x, y) = (saw.x + saw.w / 2.0, saw.y + saw.h / 2.0);
                            let now = found[0].rect;
                            !(now.x <= x && x < now.x + now.w && now.y <= y && y < now.y + now.h)
                        });
                    if moved {
                        let detail = format!("\"{name}\" is no longer where the decision saw it");
                        return Err((Reason::EvidenceChanged, detail));
                    }
                    if !holds {
                        let detail = match found.len() {
                            0 if newest.elements.is_none() => format!(
                                "frame {} carries no controls to find \"{name}\" in",
                                newest.frame_id
                            ),
                            0 => format!("\"{name}\" is not among the controls"),
                            1 => format!("\"{name}\" no longer reads as the decision saw it"),
                            n => format!("{n} controls are called \"{name}\""),
                        };
                        return Err((Reason::EvidenceChanged, detail));
                    }
                }
            }
        }
        Ok(basis.geometry)
    }

    /// How far what a click that passed its checks is meant for has slid since its basis frame, right
    /// and down: it goes to where that is now. As the controls say, or else the pictures.
    pub(crate) fn slid(&self, act: &Act) -> Point {
        let by_pictures = || {
            let at = *points(&act.action).first()?;
            let (basis, newest) = self.since_its_basis(act)?;
            let area = self.near(&at);
            let busy = self.busy_by_itself(basis.captured_us);
            let mut later = (self.frames.iter()).filter(|frame| frame.frame_id > basis.frame_id);
            later.find(|later| reaches(later, basis, &area, &busy))?;
            let (before, after) = self.pictures(basis, newest)?;
            changed_around(&before, &after, at)?;
            Some(fate(&before, &after, at, false).by)
        };
        (self.went_to(act).or_else(by_pictures)).unwrap_or_default()
    }

    /// The same by the controls alone; `None` where they do not say.
    pub(crate) fn went_to(&self, act: &Act) -> Option<Point> {
        let at = *points(&act.action).first()?;
        let (basis, newest) = self.since_its_basis(act)?;
        went(act, basis, newest, at)?.ok()
    }

    /// The basis frame of a click whose place is checked, and the newest one, when that is another.
    fn since_its_basis(&self, act: &Act) -> Option<(&FrameNote, &FrameNote)> {
        pressed(&act.action)?;
        let checked = act.guard.is_none() && matches!(act.check, Check::Auto {});
        let (basis, newest) = (self.frame_note(act.basis_frame)?, self.frames.back()?);
        (checked && basis.frame_id != newest.frame_id).then_some((basis, newest))
    }

    /// Where a change counts as one at the point.
    fn near(&self, [x, y]: &Point) -> Rect {
        let margin = self.settings.target_margin_px;
        Rect {
            x: x - margin,
            y: y - margin,
            w: 2.0 * margin,
            h: 2.0 * margin,
        }
    }

    /// Whether what the act is meant for is still at `at`, though the picture around that point is
    /// another one on the newest frame than on its basis frame. The target itself must be where it
    /// was, and be the same one: the controls say so, or nothing stands around it that the basis
    /// frame does not show, as it would in a list whose rows changed under buttons that all look
    /// alike. Or an earlier command of the reply took something away, such as a menu, and the
    /// place looks again as when the agent sent one of its last commands before it, and nothing
    /// there moved.
    ///
    /// Not for a policy: it decides anew on every frame. And what the user was `asked` about has to
    /// stand among what stood there then: their yes was to that.
    fn still_there(
        &self,
        act: &Act,
        asked: bool,
        [basis, newest]: [&FrameNote; 2],
        [before, after]: [&Picture; 2],
        at: Point,
    ) -> bool {
        let in_place = drags(&act.action);
        if act.guard.is_some() {
            return false;
        }
        let fate = fate(before, after, at, in_place);
        let same_control = || {
            // An "OK" in the place of another dialog's is another one.
            (window(basis) == window(newest)).then_some(())?;
            let (was, is) = (basis.elements.as_ref()?, newest.elements.as_ref()?);
            let control = was.at(at)?;
            control.name.as_ref()?;
            the_one(was, control)?;
            Some(the_one(is, control)? == is.at(at)?)
        };
        let as_before = || {
            let mut frames: Vec<&FrameNote> = (self.applied.iter().rev())
                .filter_map(|(id, _)| Some(&self.known.get(id)?.act))
                .filter(|earlier| {
                    earlier.agent == act.agent && earlier.basis_frame < basis.frame_id
                })
                .filter_map(|earlier| self.frame_note(earlier.basis_frame))
                .collect();
            frames.dedup_by_key(|frame| frame.frame_id);
            self.earlier_of(act).next().is_some()
                && (frames.into_iter().take(LOOKS_BACK))
                    .filter_map(|earlier| self.pictures(earlier, newest))
                    .any(|(earlier, _)| changed_around(&earlier, after, at).is_none())
                && moved(before, after, at, in_place).is_none()
        };
        fate.there && fate.nothing_new
            || !asked
                && (fate.there_if_known && same_control() == Some(true)
                    || fate.there && as_before())
    }

    /// The actions of the act's reply that were carried out before it, the last one first, each
    /// with the time of its last event; but for the waits, of which nothing comes on the screen.
    fn earlier_of(&self, act: &Act) -> impl Iterator<Item = &(String, Micros)> {
        let reply = reply_of(act);
        (self.applied.iter().rev()).filter(move |(id, _)| {
            let earlier = self.known.get(id).map(|earlier| &earlier.act);
            reply.is_some()
                && earlier.is_some_and(|earlier| {
                    reply_of(earlier) == reply && !matches!(earlier.action, Action::Wait { .. })
                })
        })
    }

    fn is_fresh(&self, frame: &FrameNote, now: Micros) -> bool {
        now.saturating_sub(frame.captured_us) <= Micros::from(self.settings.frame_fresh_ms) * 1000
    }

    /// Whether an action still waits for the screen to be seen again ([`Gate::screen_seen`]): not one
    /// that needs no check, nor any once the last frame is too old, which is why it is refused then.
    pub(crate) fn waits_for_a_picture(&self, act: &Act, now: Micros) -> bool {
        let newest = self.frames.back();
        !matches!(act.check, Check::Skip {})
            && newest.is_some_and(|frame| self.is_fresh(frame, now))
    }

    /// Whether an `open` would take an app out of sight before a frame has shown what the reply did
    /// there: the last picture of that app goes with the requests after it, and from one taken in
    /// the middle of a text a model goes back to look.
    pub(crate) fn leaves_unseen(&self, act: &Act, now: Micros) -> bool {
        let opens = |act: &Act| matches!(act.action, Action::Open { .. });
        opens(act)
            && self.earlier_of(act).next().is_some_and(|(id, end_us)| {
                let newest = self.frames.back();
                !opens(&self.known[id].act)
                    && now < end_us + SHOWN_US
                    && newest.is_none_or(|frame| frame.captured_us <= *end_us)
            })
    }

    /// Whether the window in front on the last of the first `end` frames came there while an
    /// earlier command of the act's reply was at work or the screen came to rest after it: text
    /// and keys that the agent wrote right after that command are for what it brings, as a name is
    /// for the field that a Return on a file opens, which is a window of its own in the Finder.
    ///
    /// A window of another app than on the `basis` frame came by itself, as a chat does with a
    /// message, unless that command may bring one. And a Return is for the text that the reply typed
    /// into the window: without any it would press a button there that nobody has seen.
    fn brought(&self, act: &Act, basis: &FrameNote, end: usize) -> bool {
        let front = window(&self.frames[end - 1]);
        let another = |frame: &FrameNote| window(frame) != front;
        let Some(before) = self.frames.range(..end).rposition(another) else {
            return false;
        };
        let came_us = self.frames[before + 1].captured_us;
        let timeout_us = Micros::from(self.settle.timeout_ms) * 1000;
        let its_app = window(basis).map(|(pid, _)| pid);
        let of_another = front.map(|(pid, _)| pid) != its_app;
        let may_bring = |Known { act, .. }: &Known| match &act.action {
            Action::Key { keys, .. } => switches_app(keys, self.platform),
            // The Dock's icons and the taskbar's.
            _ => act.target_pid.is_some() && act.target_pid != its_app,
        };
        let typed = |(id, end_us): &(String, Micros)| {
            came_us < *end_us && types(&self.known[id].act.action)
        };
        front.is_some()
            && !(presses(&act.action) && !self.earlier_of(act).any(typed))
            && self.earlier_of(act).any(|(id, end_us)| {
                let earlier = &self.known[id];
                let start_us = earlier.receipt.times.inject_start_us;
                start_us.is_some_and(|start_us| start_us <= came_us)
                    && came_us <= end_us + timeout_us
                    && (!of_another || may_bring(earlier))
            })
    }

    /// Whether a refusal for what the picture around the act's points shows comes too early: an
    /// earlier command of its reply is still changing the screen, as a menu does that a click
    /// before a drag has just closed. Also a moment after the screen came to rest when the newest
    /// frame shows something being drawn at a point: the frame without the menu may get here some
    /// milliseconds after that. No longer than the wait for the screen to come to rest takes.
    pub(crate) fn too_early(&self, act: &Act, now: Micros) -> bool {
        let points = points(&act.action);
        if act.guard.is_some()
            || !matches!(act.check, Check::Auto {})
            || points.is_empty()
            || self.pictures.is_none()
        {
            return false;
        }
        // Those before it that wait or are being carried out; at its own turn there is none.
        let first = self.queue.front() == Some(&act.action_id);
        let mut under_way = (self.posting.iter().map(|posting| &posting.action_id))
            .chain(self.queue.iter().filter(|_| !first));
        let reply = reply_of(act);
        if reply.is_some() && under_way.any(|id| reply_of(&self.known[id].act) == reply) {
            return true;
        }
        let quiet_us = Micros::from(self.settle.quiet_ms) * 1000;
        let timeout_us = Micros::from(self.settle.timeout_ms) * 1000;
        let being_drawn = self.frames.back().is_some_and(|newest| {
            let at_a_point = |at| reaches(newest, newest, &self.near(at), &[]);
            now < newest.captured_us + 2 * quiet_us && points.iter().any(at_a_point)
        });
        self.earlier_of(act)
            .any(|(id, end_us)| now < end_us + timeout_us && (being_drawn || !self.over(id)))
    }

    /// Whether text or a key after `open`, an action of the same reply that is over, goes to what
    /// that opened: the app the shell says it opened is in front or, where the shell cannot tell,
    /// the one the open names or one that came to the front once the open was carried out; and for
    /// the second and later ones, the window the first went to. The error says what is in front
    /// instead.
    fn in_what_opened(&self, open: &str, newest: &FrameNote) -> Result<(), String> {
        let open = &self.known[open];
        let Action::Open { target, app, .. } = &open.act.action else {
            unreachable!("only an open is followed so");
        };
        let Some(front) = &newest.frontmost else {
            return Err("no app is in front".to_owned());
        };
        if let Some(typed_in) = open.typed_in {
            return match window(newest) == Some(typed_in) {
                true => Ok(()),
                false => Err(format!(
                    "{} is in front, in another window than the text or key before it went to",
                    front.app
                )),
            };
        }
        let opened = open
            .receipt
            .way
            .as_ref()
            .and_then(|way| way.opened.as_ref());
        let its = match opened {
            Some(opened) => front.bundle_id.as_ref() == Some(opened),
            None => {
                let name = app.as_ref().unwrap_or(target);
                front.app.eq_ignore_ascii_case(name)
                    || front.bundle_id.as_ref() == Some(name)
                    || self.came_after(&open.receipt.times, front.pid)
            }
        };
        match (its, window(newest)) {
            (true, Some(_)) => Ok(()),
            (true, None) => Err(format!("{} is in front but shows no window", front.app)),
            (false, _) => Err(format!("after `open {target}` {} is in front", front.app)),
        }
    }

    /// Whether no frame shows the app `pid` in front from just before the action's first event to
    /// its last: one that came meanwhile may have come by itself, as with a message. False when
    /// no frame shows which app was in front before.
    fn came_after(&self, times: &Times, pid: i64) -> bool {
        let (Some(start_us), Some(end_us)) = (times.inject_start_us, times.inject_end_us) else {
            return false;
        };
        let fronts: Vec<_> = (self.frames.iter())
            .filter(|frame| frame.captured_us <= end_us)
            .filter_map(|frame| Some((frame.captured_us, frame.frontmost.as_ref()?.pid)))
            .collect();
        let before = fronts.iter().rposition(|(at_us, _)| *at_us <= start_us);
        before.is_some_and(|before| fronts[before..].iter().all(|(_, front)| *front != pid))
    }

    /// The pictures of `basis` and of `newest`, a frame noted after it, when both are kept and
    /// show the basis frame's image: only those can be compared at its points.
    pub(crate) fn pictures(
        &self,
        basis: &FrameNote,
        newest: &FrameNote,
    ) -> Option<(Arc<Picture>, Arc<Picture>)> {
        let pictures = self.pictures.as_ref()?;
        if newest.geometry != basis.geometry {
            return None;
        }
        let picture = |id| {
            let mut decoded = self.decoded.lock().expect("no holder panics");
            let kept = decoded.iter().position(|(kept, _)| *kept == id);
            let picture = match kept.and_then(|at| decoded.remove(at)) {
                Some((_, picture)) => picture,
                None => Arc::new(pictures.picture(id)?),
            };
            decoded.push_back((id, picture.clone()));
            if decoded.len() > KEPT_DECODED {
                decoded.pop_front();
            }
            Some(picture).filter(|p| [p.width, p.height] == basis.geometry.image)
        };
        Some((picture(basis.frame_id)?, picture(newest.frame_id)?))
    }
}
