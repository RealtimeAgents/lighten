//! The steps of a task that must not happen twice: each consequential action a policy named,
//! with its transaction id, what it acted on and how it stands. A task's next engine starts
//! from the ledger of the one before, so a purchase made under one policy is made under the
//! next one too, whatever the next one calls it.

use std::collections::BTreeMap;

use ra_protocol::{Action, ElementRole, Evidence, Point, Reason, Receipt, ReceiptStatus};
use serde::{Deserialize, Serialize};

use crate::NEAR_PX;
use crate::act::Read;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub(crate) entries: BTreeMap<String, Entry>,
    /// The transaction ids given out so far.
    count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub id: String,
    pub standing: Standing,
    /// What its last action acted on.
    pub target: Option<Target>,
    /// Its action whose result was not known when the engine ended.
    pub awaited: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Standing {
    /// Not done, as far as anything shows.
    Open,
    /// Its action ran, and its effect was not seen: it is not done again, under any name.
    Unconfirmed,
    /// Its action may have reached the machine in part, or what became of it is not known:
    /// nothing consequential runs.
    Uncertain,
    /// Its effect was seen.
    Happened,
    /// The user was asked about it and did not agree: it is not asked about again, under any name.
    Refused,
}

/// What a consequential action acts on: two actions on the same thing are the same step,
/// whatever a policy calls them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Target {
    control: Option<(ElementRole, String)>,
    point: Option<Point>,
    line: String,
}

impl Target {
    pub fn of(read: &Read) -> Target {
        let control = read.evidence.iter().find_map(|evidence| match evidence {
            Evidence::Control { role, name, .. } => Some((*role, name.clone())),
            Evidence::Unchanged { .. } => None,
        });
        let point = match &read.action {
            Action::Click { at, .. }
            | Action::Scroll { at, .. }
            | Action::MouseDown { at, .. }
            | Action::MouseUp { at, .. } => *at,
            Action::Move { to } => Some(*to),
            Action::Drag { from, to, .. } => Some(from.unwrap_or(*to)),
            _ => None,
        };
        Target {
            control,
            point,
            line: read.line.clone(),
        }
    }

    /// The same control, or points near each other, or the same keys or text.
    pub fn same(&self, other: &Target) -> bool {
        if self.control.is_some() && self.control == other.control {
            return true;
        }
        match (self.point, other.point) {
            (Some(a), Some(b)) => (a[0] - b[0]).abs() <= NEAR_PX && (a[1] - b[1]).abs() <= NEAR_PX,
            (None, None) => self.line == other.line,
            _ => false,
        }
    }
}

/// Whether an action was refused because the user did not agree to it. A question that ran out of
/// time may be put again, as long as the gate lets it.
pub(crate) fn not_agreed(reason: Option<Reason>) -> bool {
    matches!(reason, Some(Reason::ConfirmDenied | Reason::NotAgreed))
}

impl Ledger {
    /// The entry of the step a policy calls `name`, made with the next id if it is new.
    pub(crate) fn entry(&mut self, name: &str) -> &mut Entry {
        if !self.entries.contains_key(name) {
            self.count += 1;
            let made = Entry {
                id: format!("t{}", self.count),
                standing: Standing::Open,
                target: None,
                awaited: None,
            };
            self.entries.insert(name.to_string(), made);
        }
        self.entries.get_mut(name).expect("just made")
    }

    /// Whether what became of a step is not known: nothing consequential runs.
    pub(crate) fn uncertain(&self) -> bool {
        self.entries
            .values()
            .any(|entry| entry.standing == Standing::Uncertain)
    }

    /// A receipt that came after the engine that sent the action ended: the step it stood for
    /// is not done if the action was never posted, unconfirmed if it ran, and stays uncertain
    /// if it stopped part of the way.
    pub fn heard(&mut self, receipt: &Receipt) {
        let Some(entry) = self
            .entries
            .values_mut()
            .find(|entry| entry.awaited.as_deref() == Some(receipt.action_id.as_str()))
        else {
            return;
        };
        let posted = receipt.times.inject_start_us.is_some();
        match receipt.status {
            ReceiptStatus::Queued => {}
            ReceiptStatus::Applied => {
                entry.standing = Standing::Unconfirmed;
                entry.awaited = None;
            }
            ReceiptStatus::Failed | ReceiptStatus::Interrupted if posted => entry.awaited = None,
            _ if not_agreed(receipt.reason) => {
                entry.standing = Standing::Refused;
                entry.awaited = None;
            }
            _ => {
                entry.standing = Standing::Open;
                entry.awaited = None;
            }
        }
    }
}
