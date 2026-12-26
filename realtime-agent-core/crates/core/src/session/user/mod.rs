//! The user beside the task: what they are asked on the card ([`questions`], [`stands`]), what they say
//! while it is paused ([`pause_talk`]), what a program says in their name ([`client`]), and the two
//! switches ([`switches`]).

pub(super) mod client;
pub(super) mod pause_talk;
pub(super) mod questions;
pub(super) mod shows;
pub(super) mod stands;
pub(super) mod switches;
