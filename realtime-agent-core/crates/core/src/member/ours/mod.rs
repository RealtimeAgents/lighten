//! The teams that come with this crate. Each is a member written in code, with
//! nothing that another crate's would not have: one to start from.

mod listed;
mod policy_writer;
mod route;
mod switch;
mod watch;

use std::any::Any;

pub use listed::listed;
pub(crate) use listed::{can_ask, check};
pub(crate) use policy_writer::{Between, PolicyWriter};
pub use route::Route;
pub use switch::Switch;
pub use watch::Watch;

/// Whether both are of one class here, with the same values.
pub(super) fn same(one: &dyn Any, other: &dyn Any) -> bool {
    fn of<T: PartialEq + 'static>(one: &dyn Any, other: &dyn Any) -> bool {
        let one = one.downcast_ref::<T>();
        one.is_some() && one == other.downcast_ref()
    }
    of::<Watch>(one, other) || of::<Switch>(one, other) || of::<Route>(one, other)
}
