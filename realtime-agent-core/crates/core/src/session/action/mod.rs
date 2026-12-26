//! An action, from the line a model wrote to what came of it: whether it goes, and sending it
//! ([`act`], [`alone`]); who has the right to act ([`right`]); where it lands ([`locate`],
//! [`arriving`], [`reveal`], [`find`]); and what is different on the screen after it ([`effect`],
//! [`looks`]).

pub(super) mod act;
pub(super) mod alone;
pub(super) mod arriving;
pub(super) mod effect;
pub(super) mod find;
pub(super) mod locate;
pub(super) mod looks;
pub(super) mod reveal;
pub(super) mod right;
pub(super) mod track;
