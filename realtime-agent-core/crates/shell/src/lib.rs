//! The parts of a desktop shell that do not name the system they run on. A shell gives them the
//! system: where events go ([`poster::EventSink`]), what lies under an action
//! ([`risk::Under`]), the controls of a window ([`controls::Controls`]). `realtime-agent-win` and
//! `realtime-agent-linux` are made of them. The Mac's shell is Swift (`realtime-agent-mac`), whose
//! behaviour these follow; it asks here too what the pages want to know ([`pages`]) and where its small windows
//! are ([`overlay`]), through `crates/library`.

mod about;
pub mod accounts;
pub mod alone;
pub mod ask_first;
pub mod avatar;
pub mod borrow;
pub mod bridge;
mod carried;
pub mod change;
pub mod chinese;
pub mod combo;
pub mod config;
pub mod controls;
pub mod cursor;
pub mod elements;
pub mod examples;
pub mod executor;
pub mod frames;
pub mod here;
pub mod history;
pub mod invented;
pub mod keyboard;
pub mod landing;
mod later;
pub mod listening;
pub mod live;
pub mod mcp;
pub mod message;
pub mod open_target;
pub mod overlay;
pub mod pages;
pub mod passwords;
pub mod person;
pub mod place;
pub mod plan;
pub mod poster;
pub mod privacy;
pub mod questions;
pub mod reading;
pub mod renewal;
pub mod risk;
pub mod run_task;
pub mod serve;
pub mod session;
pub mod settings;
pub mod sheet;
pub mod sign_in;
pub mod speech;
pub mod storage;
pub mod talk;
pub mod terminal;
pub mod try_voice;
pub mod update;
