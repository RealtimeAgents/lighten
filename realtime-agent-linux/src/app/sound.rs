//! Live's microphone and speakers: not on Linux yet. What the talk key needs is the app's own
//! (`ra_desktop::microphone`).

use ra_desktop::live::Ears;
use ra_protocol::Micros;
use ra_shell::live::{Audio, Tell};
use ra_words::{Wording, say};

/// What stands in the place of the devices: the menu does not offer Live, and nothing else opens
/// them.
pub struct NoDevices;

impl Ears for NoDevices {
    fn lacks(&self) -> Option<Wording> {
        Some(say!("sound.no_live_linux"))
    }

    fn settings(&self) -> Wording {
        say!("place.sound_linux")
    }

    fn open(&self, _: bool) -> Box<dyn Audio> {
        Box::new(NoDevices)
    }

    fn awake(&self) -> Micros {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: it writes one structure. This clock stands still while the computer sleeps.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut now) };
        now.tv_sec as Micros * 1_000_000 + now.tv_nsec as Micros / 1_000
    }
}

impl Audio for NoDevices {
    fn start(&mut self, _: Tell) -> Result<(), Wording> {
        Err(say!("sound.no_live_linux"))
    }

    fn stop(&mut self) {}

    fn mute(&mut self, _: bool) {}

    fn play(&mut self, _: &[u8]) {}

    fn hush(&mut self) {}
}
