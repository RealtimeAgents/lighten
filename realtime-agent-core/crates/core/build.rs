//! Tells the library which commit it is built from, for the first record of a run: `git`'s short
//! name of it, with a `+` when a tracked file was changed since. A copy without its history is
//! given it as `RA_COMMIT`.

use std::process::Command;

fn main() {
    let git = |args: &[&str]| {
        let run = Command::new("git").args(args).output().ok()?;
        let said = run.status.success().then_some(run.stdout)?;
        Some(String::from_utf8(said).ok()?.trim().to_owned())
    };
    println!("cargo::rerun-if-env-changed=RA_COMMIT");
    // The crates, for the `+`, and the list of what HEAD was, which every commit adds to.
    println!("cargo::rerun-if-changed=..");
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]) {
        println!("cargo::rerun-if-changed={log}");
    }
    let commit = std::env::var("RA_COMMIT").ok().or_else(|| {
        let commit = git(&["rev-parse", "--short=12", "HEAD"])?;
        let changed = git(&["status", "--porcelain", "--untracked-files=no", ".."])?;
        Some(commit + if changed.is_empty() { "" } else { "+" })
    });
    println!("cargo::rustc-env=RA_COMMIT={}", commit.unwrap_or_default());
}
