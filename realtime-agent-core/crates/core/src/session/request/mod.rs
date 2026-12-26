//! Asking an agent's model: what a request is made of ([`pieces`], [`shown`], [`replies`], [`tell`]),
//! the one way each goes out ([`requests`]), and what is done to answer sooner or all the same: a
//! guess at what the user is saying ([`speculation`]), typing while the model still writes
//! ([`typing`]), the backup model ([`backup`]). What keeps a model from answering is told by
//! [`trouble`].

pub(super) mod asking;
pub(super) mod backup;
pub(super) mod pieces;
pub(super) mod reading;
pub(super) mod replies;
pub(super) mod requests;
pub(super) mod shown;
pub(super) mod speculation;
pub(super) mod tell;
pub(super) mod trouble;
pub(super) mod typing;
