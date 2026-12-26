//! `live-sound`: Live's devices on this computer. It plays a voice that Windows makes, listens to
//! how it comes back, and says how much of it is left once the echo is taken out. Of what the
//! microphone hears only the loudness is kept.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ra_shell::live::capture::Capture;
use ra_shell::live::echo::Echo;
use ra_shell::live::playback::{Playback, level};
use ra_shell::live::{Audio, HEARD_RATE, Sound, VOICE_RATE};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Storage::Streams::DataReader;
use windows::core::HSTRING;

use super::{Chosen, Devices, Microphone, Speakers, Wake, said};
use crate::app::system;

const WORDS: &str = "This is Lighten. It says a few sentences through your speakers, and \
                     listens to how they come back into the microphone. In a call the other side \
                     would hear them twice. Here nobody should hear them at all.";

/// The room is listened to for this long before anything is played.
const ROOM: Duration = Duration::from_millis(1500);
/// The app's canceller has this long to find how late the voice comes back.
const LEARNS: Duration = Duration::from_millis(1500);

/// Samples of [`VOICE_RATE`] of the words above, as 16 bits each. Nothing is played.
pub fn voice() -> Result<Vec<u8>, String> {
    let made = || -> windows::core::Result<Vec<u8>> {
        let made = SpeechSynthesizer::new()?.SynthesizeTextToStreamAsync(&HSTRING::from(WORDS))?;
        let stream = made.join()?;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        let size = reader.LoadAsync(stream.Size()? as u32)?.join()?;
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    };
    let file = made().map_err(|error| format!("Windows made no voice: {}", error.message()))?;
    // A WAV file: its parts, each with a name and a length.
    let (mut rate, mut samples, mut rest) = (0, Vec::new(), file.get(12..).unwrap_or_default());
    while let Some((head, more)) = rest.split_first_chunk::<8>() {
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let part = &more[..length.min(more.len())];
        match &head[..4] {
            b"fmt " => {
                let [low, high] = [part[4], part[5]];
                rate = u32::from_le_bytes([low, high, part[6], part[7]]);
            }
            b"data" => {
                let twos = part.as_chunks::<2>().0.iter();
                samples = twos
                    .map(|two| f32::from(i16::from_le_bytes(*two)))
                    .collect();
            }
            _ => {}
        }
        rest = &more[(length + length % 2).min(more.len())..];
    }
    if samples.is_empty() || rate == 0 {
        return Err("Windows made a voice of a kind this test does not read.".into());
    }
    // Between two samples lies what lies between them: good enough to be heard and taken out.
    let step = f64::from(rate) / f64::from(VOICE_RATE);
    let count = (samples.len() as f64 / step) as usize;
    let at = |index: usize| {
        let place = index as f64 * step;
        let (left, part) = (place as usize, place.fract() as f32);
        let next = samples.get(left + 1).copied().unwrap_or(0.0);
        samples[left] * (1.0 - part) + next * part
    };
    Ok((0..count)
        .flat_map(|index| (at(index) as i16).to_le_bytes())
        .collect())
}

fn db(loud: f32) -> f32 {
    20.0 * loud.max(1e-6).log10()
}

/// How loud the loudest 300 ms are, which a voice's words are and its pauses are not.
fn loudest(samples: &[f32]) -> f32 {
    let parts = samples.chunks(HEARD_RATE as usize * 3 / 10).map(level);
    db(parts.fold(0.0, f32::max))
}

struct Found {
    /// In decibels of the loudest there can be: the room before, the voice as the microphone gave
    /// it, and what was left of it.
    room: f32,
    back: f32,
    left: f32,
    /// How often it was taken for the user's.
    taken: usize,
}

/// Plays the voice once and listens, with the echo taken out by the app or, with `by_windows`, by
/// Windows; none where Windows does not.
fn listens(chosen: &Chosen, voice: &[u8], by_windows: bool) -> Result<Option<Found>, String> {
    let said = |error| said(&error);
    let plays = chosen.plays.as_ref().ok_or("nothing is to be played")?;
    let microphone = match by_windows {
        true => Microphone::without(&chosen.hears, plays).ok().flatten(),
        false => Some(Microphone::open(&chosen.hears).map_err(said)?),
    };
    let Some(microphone) = microphone else {
        return Ok(None);
    };
    let speakers = Speakers::open(plays).map_err(said)?;
    let playback = Playback::default();
    let echo = (!by_windows).then(Echo::default);
    let mut capture = Capture::new(playback.clone(), echo, false);
    let (mut before, mut after, mut taken) = (Vec::new(), Vec::new(), 0);
    speakers
        .fill(&playback, |given| capture.played(given))
        .and_then(|()| speakers.start())
        .and_then(|()| microphone.start())
        .map_err(said)?;
    let time = Duration::from_secs_f64(voice.len() as f64 / 2.0 / f64::from(VOICE_RATE));
    let (wake, begun, mut plays) = (Wake::new(), Instant::now(), false);
    while begun.elapsed() < ROOM + time + Duration::from_millis(500) {
        if !plays && begun.elapsed() >= ROOM {
            plays = true;
            playback.enqueue(voice);
        }
        wake.wait(
            &[&microphone.due, &speakers.due],
            Duration::from_millis(100),
        );
        let filled = speakers.fill(&playback, |given| capture.played(given));
        filled.map_err(said)?;
        let read = microphone.read(|samples, at| {
            before.extend_from_slice(samples);
            let heard = capture.captured(samples, at);
            taken += heard.speaking.iter().filter(|on| **on).count();
            for chunk in heard.chunks {
                let twos = chunk.as_chunks::<2>().0.iter();
                let samples = twos.map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0);
                after.extend(samples);
            }
        });
        read.map_err(said)?;
    }
    let sample = |time: Duration| (time.as_secs_f64() * f64::from(HEARD_RATE)) as usize;
    let part = |all: &[f32], from: Duration, to: Duration| {
        let [from, to] = [from, to].map(|time| sample(time).min(all.len()));
        loudest(&all[from..to])
    };
    let end = ROOM + time;
    Ok(Some(Found {
        room: part(&before, Duration::from_millis(300), ROOM),
        back: part(&before, ROOM + LEARNS, end),
        left: part(&after, ROOM + LEARNS, end),
        taken,
    }))
}

/// Whether Windows has written down that this program's microphone is closed, which is when its
/// own sign goes out.
fn closed() -> Option<bool> {
    let program = std::env::current_exe().ok()?;
    let name = program.to_str()?.replace('\\', "#");
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        let stopped = system::microphone_stopped(&name)?;
        if stopped || Instant::now() > end {
            return Some(stopped);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Live's own devices, open for two seconds.
fn opens() -> Result<String, String> {
    let (tell, told) = std::sync::mpsc::channel();
    let pieces = Arc::new(AtomicUsize::new(0));
    let counts = pieces.clone();
    let mut devices = Devices::new(true);
    let begun = Instant::now();
    devices.start(Box::new(move |sound| match sound {
        Sound::Chunk(_) => {
            counts.fetch_add(1, Ordering::Relaxed);
        }
        Sound::Opened => drop(tell.send(Ok(begun.elapsed()))),
        Sound::Failed(why) => drop(tell.send(Err(why))),
        _ => {}
    }))?;
    let opened = told.recv_timeout(Duration::from_secs(10));
    let opened = opened.map_err(|_| "the devices did not open within ten seconds")??;
    std::thread::sleep(Duration::from_secs(2));
    devices.stop();
    let pieces = pieces.load(Ordering::Relaxed);
    let words = format!(
        "opened in {} ms; {pieces} pieces of 20 ms came in 2 seconds",
        opened.as_millis()
    );
    match pieces >= 90 {
        true => Ok(words),
        false => Err(words),
    }
}

pub fn run() -> Result<String, String> {
    let _ = wasapi::initialize_mta();
    let voice = voice()?;
    let mut lines = vec![opens()?];
    let mut wrong = Vec::new();
    let chosen = Chosen::now(true)?;
    let app = listens(&chosen, &voice, false)?.ok_or("the microphone did not open")?;
    let windows = listens(&chosen, &voice, true)?;
    lines.push(format!(
        "the room is at {:.0} dB, the voice came back at {:.0} dB",
        app.room, app.back
    ));
    let comes_back = app.back > app.room + 6.0;
    if !comes_back {
        lines.push(
            "so little comes back that nothing is to be taken out: headphones, or the speakers \
             are very low"
                .into(),
        );
    }
    let used = windows.is_some();
    match &windows {
        Some(found) => lines.push(format!("Windows leaves {:.0} dB of it", found.left)),
        None => lines.push(
            "Windows takes nothing out with this microphone and these speakers, or does not say so"
                .into(),
        ),
    }
    lines.push(format!("the app leaves {:.0} dB of it", app.left));
    lines.push(format!(
        "Live uses {} here",
        if used { "Windows'" } else { "the app's" }
    ));
    let found = windows.as_ref().unwrap_or(&app);
    if comes_back && found.left > app.back - 15.0 && found.left > app.room + 6.0 {
        wrong.push(format!(
            "too much of the voice is left: {:.0} dB",
            found.left
        ));
    }
    for (who, found) in [("the app's", Some(&app)), ("Windows'", windows.as_ref())] {
        if let Some(found) = found.filter(|found| found.taken > 0) {
            wrong.push(format!(
                "with {who} the voice was taken for the user's {} times (or somebody spoke)",
                found.taken
            ));
        }
    }
    match closed() {
        Some(true) => lines.push("Windows says that the microphone is closed again".into()),
        Some(false) => wrong.push("Windows says that the microphone is still open".into()),
        None => lines.push("Windows wrote nothing down about this program's microphone".into()),
    }
    match wrong.is_empty() {
        true => Ok(lines.join("\n")),
        false => {
            lines.extend(wrong);
            Err(lines.join("\n"))
        }
    }
}
