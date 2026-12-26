//! The names of a team that does a part of the work in another. Its own code calls its members as it
//! always does, and the session tells them from those of the other teams by the place it stands in.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use crate::cx::{Cx, NoAnswer, Refused, Step};
use crate::hand::{Check, Effect, Hand, HandLimits, Outcome, Place, Proposal, Sent};
use crate::round::{Info, Reply, Round, RoundLimits, Steps, View};

/// A team in the place `place` of another: whom it calls `main` is `place.main` in the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inside {
    /// What the session calls the team itself.
    place: String,
    /// What it calls itself, when it is a member written in code.
    itself: Option<String>,
    /// What it calls its members.
    members: BTreeSet<String>,
}

impl Inside {
    pub(crate) fn new(place: &str, itself: Option<String>, members: BTreeSet<String>) -> Self {
        Self {
            place: place.into(),
            itself,
            members,
        }
    }

    /// The same, for a team that stands in the place `place` of a third with all it has.
    pub(crate) fn deeper(&self, place: &str) -> Self {
        Self {
            place: join(place, &self.place),
            ..self.clone()
        }
    }

    /// The session's name for whom the team calls `name`. Who is no member of its own has one name
    /// everywhere: a command-line agent, say.
    pub(crate) fn outside(&self, name: &str) -> String {
        if self.itself.as_deref() == Some(name) {
            self.place.clone()
        } else if self.members.contains(name) {
            join(&self.place, name)
        } else {
            name.into()
        }
    }

    /// The team's name for whom the session calls `name`.
    pub(crate) fn within<'a>(&'a self, name: &'a str) -> &'a str {
        match name.strip_prefix(&self.place) {
            Some("") => self.itself.as_deref().unwrap_or(name),
            Some(rest) => rest.strip_prefix('.').unwrap_or(name),
            None => name,
        }
    }
}

/// What the session calls the member `name` of the team in `place`.
pub(crate) fn join(place: &str, name: &str) -> String {
    format!("{place}.{name}")
}

/// A hand or a round of such a team: it hears of the members by the names the team has for them.
struct Called<T: ?Sized> {
    one: Arc<T>,
    names: Arc<Inside>,
}

impl Inside {
    pub(crate) fn hand(self: &Arc<Self>, one: Arc<dyn Hand>) -> Arc<dyn Hand> {
        let names = self.clone();
        Arc::new(Called { one, names })
    }

    pub(crate) fn round(self: &Arc<Self>, one: Arc<dyn Round>) -> Arc<dyn Round> {
        let names = self.clone();
        Arc::new(Called { one, names })
    }
}

impl<T: ?Sized> Called<T> {
    fn cx(&self, cx: &Cx) -> Cx {
        Cx {
            inside: Some(self.names.clone()),
            ..cx.clone()
        }
    }

    fn who<'a>(&'a self, name: &'a str) -> Cow<'a, str> {
        self.names.within(name).into()
    }

    fn a<'a>(&'a self, a: &'a Proposal<'_>) -> Proposal<'a> {
        Proposal {
            who: self.who(&a.who),
            ..a.clone()
        }
    }
}

impl Hand for Called<dyn Hand> {
    fn name(&self) -> &str {
        self.one.name()
    }

    fn limits(&self) -> HandLimits {
        self.one.limits()
    }

    fn find(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>) -> Step<Result<Place<'static>, Refused>> {
        self.one.clone().find(&self.cx(cx), &self.a(a))
    }

    fn act(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>, at: &Place<'_>) -> Step<Outcome> {
        self.one.clone().act(&self.cx(cx), &self.a(a), at)
    }

    fn check(self: Arc<Self>, cx: &Cx, a: &Proposal<'_>, at: &Place<'_>) -> Step<Check> {
        self.one.clone().check(&self.cx(cx), &self.a(a), at)
    }

    fn verify(self: Arc<Self>, cx: &Cx, sent: &Sent<'_>) -> Step<Effect> {
        self.one.clone().verify(&self.cx(cx), sent)
    }

    fn wait_for_effect(&self, a: &Proposal<'_>) -> bool {
        self.one.wait_for_effect(&self.a(a))
    }
}

impl Round for Called<dyn Round> {
    fn name(&self) -> &str {
        self.one.name()
    }

    fn limits(&self) -> RoundLimits {
        self.one.limits()
    }

    fn see(self: Arc<Self>, cx: &Cx, view: &View<'_>) -> Step<View<'static>> {
        self.one.clone().see(&self.cx(cx), &self.view(view))
    }

    fn decide(self: Arc<Self>, cx: &Cx, view: &View<'_>) -> Step<Result<Reply, NoAnswer>> {
        self.one.clone().decide(&self.cx(cx), &self.view(view))
    }

    fn think(self: Arc<Self>, cx: &Cx, info: Info) -> Option<Steps> {
        self.one.clone().think(&self.cx(cx), info)
    }

    fn keeps(&self) -> usize {
        self.one.keeps()
    }
}

impl Called<dyn Round> {
    fn view<'a>(&'a self, view: &'a View<'_>) -> View<'a> {
        View {
            who: self.who(&view.who),
            ..view.clone()
        }
    }
}
