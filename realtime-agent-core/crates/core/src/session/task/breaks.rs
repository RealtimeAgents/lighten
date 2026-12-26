//! Work under way is taken back here: whoever does it says why ([`Break`]), and each thing that can
//! be under way says in its own file, in one function, what comes of it then. That function names
//! every cause, so a new cause does not build before every thing has answered it. What was before is
//! in [`Broke`].
//!
//! Something else, and not here: one agent's reply that is cut (`stop_run`, `interrupt`), an agent of
//! a team that is taken its work (`take_back_from`), a policy that ends by itself, by its owner or
//! because the screen it was for is gone (`policy/mod.rs`). What the task waits for (`awaited.rs`) stands
//! still with it, and is over with the words it hears (`task_hears`), whose model is told.

use ra_protocol::Holder;

use crate::session::Session;

/// What breaks off work under way. The user's words and the task's end have their record and their
/// step on the card in the midst of it: each moment is a cause of its own, in this order.
#[derive(Clone, Copy)]
pub(in crate::session) enum Break<'a> {
    /// There are more words for the task under way, the user's or a client's.
    Words,
    /// The task has them, and so has the card. `works`: the acting agent was at work, and neither
    /// waited nor had asked the user.
    Heard { works: bool },
    /// A new task begins.
    Begins,
    /// The task stands still until the user lets it go on, whatever it was paused for.
    Pause,
    /// Nothing may act any more: the user took the mouse, pressed the stop key or said the word, a
    /// client stopped it, a permission or the displays changed, the budget is spent. `silent`: Live
    /// speaks no further either. `gate`: how the gate says it, where it was the gate.
    Stop {
        silent: bool,
        gate: Option<&'a Holder>,
    },
    /// The task under way is stopped where it stands, by one of its limits or the gate's no: its end
    /// follows.
    Halt,
    /// The task ends, and still counts as running.
    Ends,
    /// It runs no more.
    Ended,
    /// Its end is in the records and on the card.
    Told,
    /// The session ends.
    Left,
}

/// How it was when work was broken off.
pub(in crate::session) struct Broke {
    /// Whether the agents had let go of the mouse and the keyboard themselves
    /// ([`Session::has_let_go`]).
    pub(in crate::session) had_let_go: bool,
    /// Whether it looks so now that their replies are cut, which is what the user's hand goes by
    /// where no agent had the right to act (`live_input`).
    pub(in crate::session) looks_let_go: bool,
    /// Whether an instant command was under way.
    pub(in crate::session) instant: bool,
}

type Thing = fn(&mut Session, Break<'_>);

impl Session {
    /// Takes back what is under way, as `by` asks for. The one place that does, and the one that
    /// holds the order; the caller has the task's state, the records, the card and the words to the
    /// user.
    pub(in crate::session) fn break_off(&mut self, by: Break<'_>) -> Broke {
        // Asked first: an agent whose action was dropped, or whose reply is cut off, looks as if it
        // had let go by itself.
        let had_let_go = self.has_let_go();
        let instant = self.instants.busy();
        // Before the rest: what the gate dropped is over, and it is not asked to take that back.
        if let Break::Stop {
            gate: Some(holder), ..
        } = by
        {
            self.gate_dropped(holder);
        }
        // Each has all of them, or it does not build.
        let things: [Thing; 13] = match by {
            Break::Words
            | Break::Heard { .. }
            | Break::Begins
            | Break::Stop { .. }
            | Break::Halt
            | Break::Ends
            | Break::Ended
            | Break::Told => [
                // First, for nothing that the rest sets off may still count for the work before.
                Self::work_break,
                Self::right_break,
                Self::guess_break,
                // Before its own policy ends: Live that was stopped is not to speak of that.
                Self::live_break,
                Self::policy_break,
                // After the policy, whose actions are among those the gate is to take back.
                Self::instants_break,
                // Before the targets and the replies they were asked for: with those they would go
                // unrecorded.
                Self::asks_break,
                Self::locates_break,
                Self::replies_break,
                Self::talk_break,
                // What they work for is void by now, and the jobs are some of theirs.
                Self::members_break,
                // Before the jobs that some are about.
                Self::questions_break,
                Self::jobs_break,
            ],
            // The same, but that the policy is held before Live hears of it: so they stand in the
            // records.
            Break::Pause => [
                Self::work_break,
                Self::right_break,
                Self::guess_break,
                Self::policy_break,
                Self::live_break,
                Self::instants_break,
                Self::asks_break,
                Self::locates_break,
                Self::replies_break,
                Self::talk_break,
                Self::members_break,
                Self::questions_break,
                Self::jobs_break,
            ],
            // Nothing goes on, and all of it is only written down, in this order: the members with
            // their work, the replies, the questions, and Live, whose last record has what it cost.
            Break::Left => [
                Self::members_break,
                Self::work_break,
                Self::right_break,
                Self::guess_break,
                Self::policy_break,
                Self::instants_break,
                Self::replies_break,
                Self::asks_break,
                Self::locates_break,
                Self::talk_break,
                Self::live_break,
                Self::questions_break,
                Self::jobs_break,
            ],
        };
        self.whose.breaks_off(true);
        for thing in things {
            thing(self, by);
        }
        self.whose.breaks_off(false);
        Broke {
            had_let_go,
            looks_let_go: self.has_let_go(),
            instant,
        }
    }
}
