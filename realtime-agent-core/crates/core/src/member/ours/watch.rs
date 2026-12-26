//! A stronger model watches and gives advice.

use std::time::Duration;

use futures_util::future::{pending, select_all};

use crate::member::{Cx, Done, Goal, Job, Member, Screens};

/// `worker` does the work. Others look at the screen now and then, and at what was done since, and
/// may write it a note. Whether the task is finished when it says so, the session asks, as of any
/// ([`crate::DoneCheckConfig`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    pub worker: String,
    /// The agents that look on, which never act: each with how often, in seconds above 0. One
    /// without that looks only when something else has it look.
    pub watchers: Vec<(String, Option<f64>)>,
}

impl Member for Watch {
    fn members(&self) -> Vec<String> {
        let watchers = self.watchers.iter().map(|(name, _)| name);
        std::iter::once(&self.worker)
            .chain(watchers)
            .cloned()
            .collect()
    }

    fn begins(&self) -> Option<String> {
        Some(self.worker.clone())
    }

    fn acquainted(&self) -> bool {
        true
    }

    async fn run(&self, cx: &Cx, goal: Goal) -> Done {
        let watcher = |(name, every): &(String, Option<f64>)| {
            let every = every.map(|every| cx.every(Duration::from_secs_f64(every)));
            (cx.beside(name, &goal), every)
        };
        let mut watchers: Vec<_> = self.watchers.iter().map(watcher).collect();
        let worker = cx.work(&self.worker, goal.kept_at());
        loop {
            tokio::select! {
                done = worker.done() => return done,
                watcher = due(&mut watchers) => watcher.look(),
            }
        }
    }
}

/// The next watcher whose time has come.
async fn due(watchers: &mut [(Job, Option<Screens>)]) -> &Job {
    let looks = watchers.iter_mut().filter_map(|(watcher, every)| {
        let every = every.as_mut()?;
        Some(Box::pin(async {
            every.next().await;
            &*watcher
        }))
    });
    let looks: Vec<_> = looks.collect();
    match looks.is_empty() {
        true => pending().await,
        false => select_all(looks).await.0,
    }
}
