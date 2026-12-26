//! A task from its beginning to its end: what belongs to it ([`of_task`]), what differs between an
//! ordinary one and a persistent one ([`rules`], [`keep_going`]), what it may use ([`limits`],
//! [`books`]), what it knows of what came before ([`earlier`], [`began`], [`memory`]), how it waits
//! ([`wait`], [`persistent`], [`awaited`]), and how it is paused or broken off ([`pause`], [`breaks`]).
//! What is done at once and is no task is here too ([`instants`], [`operations`]).

pub(super) mod awaited;
pub(super) mod began;
pub(super) mod books;
pub(super) mod breaks;
pub(super) mod budget;
pub(super) mod course;
pub(super) mod earlier;
pub(super) mod instants;
pub(super) mod keep_going;
pub(super) mod limits;
pub(super) mod memory;
pub(super) mod of_task;
pub(super) mod operations;
pub(super) mod pause;
pub(super) mod persistent;
pub(super) mod rules;
pub(super) mod wait;
