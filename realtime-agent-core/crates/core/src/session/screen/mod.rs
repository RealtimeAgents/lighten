//! The screen as the session knows it: which display ([`screens`]), what a model may see of it
//! ([`hidden`], [`passwords`]), what it showed before ([`past`], [`recent`], [`changes`],
//! [`app_before`]), and more of it than a frame has, when a model asks for that ([`looks`], [`zoom`],
//! [`whole`], [`page_text`]). [`working`]
//! is the app an agent works in.

pub(super) mod app_before;
pub(super) mod changes;
pub(super) mod hidden;
pub(super) mod looks;
pub(super) mod page_text;
pub(super) mod passwords;
pub(super) mod past;
pub(super) mod recent;
pub(super) mod screens;
pub(super) mod whole;
pub(super) mod working;
pub(super) mod zoom;
