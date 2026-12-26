//! Live's microphone and speakers: the ones chosen in Windows' sound settings, both on one thread
//! while Live is on.
//!
//! What the speakers play is taken out of what the microphone hears. Where Windows does it (from
//! Windows 11 22H2 on, with a driver that lets the program name the speakers, or with Windows' own
//! effect), it does; anywhere else the app does ([`ra_shell::live::echo`]).

pub mod trial;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ra_desktop::live::Ears;
use ra_protocol::Micros;
use ra_shell::live::capture::Capture;
use ra_shell::live::echo::Echo;
use ra_shell::live::playback::Playback;
use ra_shell::live::reopen::Reopen;
use ra_shell::live::{Audio, HEARD_RATE, Sound, Tell, VOICE_RATE};
use ra_words::{Wording, say};
use wasapi::{
    AudioCaptureClient, AudioClient, AudioClientProperties, AudioRenderClient, Device,
    DeviceEnumerator, DeviceEventCallbacks, DeviceEventRegistration, Direction, Role, SampleType,
    StreamCategory, StreamMode, WasapiError, WaveFormat,
};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, ERROR_NOT_FOUND, HANDLE};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_IN_USE, AUDIO_DUCKING_OPTIONS_DO_NOT_DUCK_OTHER_STREAMS, IAudioClient,
    IAudioClientDuckingControl,
};
use windows::Win32::Media::KernelStreaming::AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
use windows::core::{HRESULT, Interface, w};

use super::system;

/// How much the devices hold at once, in units of 100 ns: 20 ms, which is what is still heard after
/// the voice is dropped.
const HELD: i64 = 200_000;
/// A microphone that has given sound and gives none for this long is opened anew: some do so after
/// the computer slept, and say nothing.
const SILENT: Duration = Duration::from_secs(1);
/// One change is told several times, as each of a headset's two devices comes or goes.
const SETTLE: Duration = Duration::from_millis(250);

/// This computer's, for Live.
pub struct Own;

impl Ears for Own {
    fn lacks(&self) -> Option<Wording> {
        if !system::hears() {
            return Some(say!("sound.not_let"));
        }
        let there =
            DeviceEnumerator::new().and_then(|all| all.get_default_device(Direction::Capture));
        there.is_err().then(|| say!("sound.no_microphone_windows"))
    }

    fn settings(&self) -> Wording {
        say!("place.sound_windows")
    }

    fn open(&self, aloud: bool) -> Box<dyn Audio> {
        Box::new(Devices::new(aloud))
    }

    fn awake(&self) -> Micros {
        awake()
    }
}

fn code(error: &WasapiError) -> HRESULT {
    match error {
        WasapiError::Windows(error) => HRESULT(error.code().0),
        _ => HRESULT(0),
    }
}

/// Why a device did not open or stopped, in words for the user.
pub fn said(error: &WasapiError) -> Wording {
    let code = code(error);
    if code == E_ACCESSDENIED {
        return say!("sound.not_let");
    }
    if code == AUDCLNT_E_DEVICE_IN_USE {
        return say!("sound.in_use");
    }
    say!("sound.failed", why = error.to_string())
}

fn format(rate: u32) -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, rate as usize, 1, None)
}

/// Windows changes the format from and to the device's own.
const MODE: StreamMode = StreamMode::EventsShared {
    autoconvert: true,
    buffer_duration_hns: HELD,
};

pub struct Speakers {
    client: AudioClient,
    out: AudioRenderClient,
    due: wasapi::Handle,
}

impl Speakers {
    pub fn open(device: &Device) -> Result<Self, WasapiError> {
        let mut client = device.get_iaudioclient()?;
        client.initialize_client(&format(VOICE_RATE), Direction::Render, MODE, None)?;
        Ok(Self {
            out: client.get_audiorenderclient()?,
            due: client.set_get_eventhandle()?,
            client,
        })
    }

    fn start(&self) -> Result<(), WasapiError> {
        self.client.start_stream()
    }

    /// Gives them all they have room for; `gives` hears of it too.
    pub fn fill(
        &self,
        playback: &Playback,
        mut gives: impl FnMut(&[f32]),
    ) -> Result<(), WasapiError> {
        let mut block = vec![0.0; self.client.get_available_space_in_frames()? as usize];
        playback.give(&mut block);
        gives(&block);
        let bytes: Vec<u8> = block.iter().flat_map(|one| one.to_le_bytes()).collect();
        self.out.write_to_device(&bytes, None)
    }
}

pub struct Microphone {
    client: AudioClient,
    sound: AudioCaptureClient,
    due: wasapi::Handle,
}

impl Microphone {
    fn new(client: AudioClient) -> Result<Self, WasapiError> {
        Ok(Self {
            sound: client.get_audiocaptureclient()?,
            due: client.set_get_eventhandle()?,
            client,
        })
    }

    pub fn open(device: &Device) -> Result<Self, WasapiError> {
        let mut client = device.get_iaudioclient()?;
        client.initialize_client(&format(HEARD_RATE), Direction::Capture, MODE, None)?;
        Self::new(client)
    }

    /// With what `speakers` play taken out by Windows; none where it does not, or does not say of
    /// which speakers.
    pub fn without(device: &Device, speakers: &Device) -> Result<Option<Self>, WasapiError> {
        let mut client = device.get_iaudioclient()?;
        // Only a stream of this kind has the effect.
        let kind = AudioClientProperties::new().set_category(StreamCategory::Communications);
        client.set_properties(kind)?;
        client.initialize_client(&format(HEARD_RATE), Direction::Capture, MODE, None)?;
        // The user can turn an effect off in Windows' settings.
        let effects = client.get_audio_effects_manager()?.get_audio_effects()?;
        let mut effects = effects.iter().flatten();
        let cancels = effects.any(|effect| {
            effect.id.to_u128() == AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION.to_u128()
                && effect.state.0 != 0
        });
        if !cancels {
            return Ok(None);
        }
        let control = client.get_aec_control()?;
        control.set_echo_cancellation_render_endpoint(Some(speakers.get_id()?))?;
        leaves_others_loud(&client);
        Self::new(client).map(Some)
    }

    fn start(&self) -> Result<(), WasapiError> {
        self.client.start_stream()
    }

    /// Hands over what there is, each piece with the time of its first sample.
    pub fn read(&self, mut heard: impl FnMut(&[f32], Micros)) -> Result<(), WasapiError> {
        let mut bytes = Vec::new();
        while let Some(frames @ 1..) = self.sound.get_next_packet_size()? {
            bytes.resize(frames as usize * 4, 0);
            let (frames, about) = self.sound.read_from_device(&mut bytes)?;
            let samples = bytes[..frames as usize * 4].as_chunks::<4>().0.iter();
            let samples: Vec<f32> = samples.map(|four| f32::from_le_bytes(*four)).collect();
            // One without its time counts as heard now, or nothing would be heard again after the
            // microphone was muted.
            let at = match about.flags.timestamp_error {
                true => now(),
                false => about.timestamp / 10,
            };
            heard(&samples, at);
        }
        Ok(())
    }
}

/// Windows turns every other sound down by four fifths while a program talks with somebody, which
/// Live does for as long as it is on. It only asks: a Windows that will not hear of it goes on.
fn leaves_others_loud(client: &AudioClient) {
    // SAFETY: the two types are the same pointer to the same interface of Windows', named by two
    // versions of one library; it is only borrowed, for as long as `client` is there.
    unsafe {
        let raw = std::mem::transmute_copy(client.as_iaudioclient());
        if let Some(client) = IAudioClient::from_raw_borrowed(&raw)
            && let Ok(control) = client.GetService::<IAudioClientDuckingControl>()
        {
            let not = AUDIO_DUCKING_OPTIONS_DO_NOT_DUCK_OTHER_STREAMS;
            let _ = control.SetDuckingOptionsForCurrentStream(not);
        }
    }
}

/// The clock of the devices' times, in microseconds.
pub fn now() -> Micros {
    let (mut now, mut second) = (0, 0);
    // SAFETY: each writes one number, and neither fails on a system this runs on.
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut second);
    }
    (i128::from(now) * 1_000_000 / i128::from(second.max(1))) as Micros
}

/// A clock that stands still while the computer sleeps, in microseconds.
fn awake() -> Micros {
    let mut now = 0;
    // SAFETY: it writes one number.
    let _ = unsafe { QueryUnbiasedInterruptTime(&mut now) };
    now / 10
}

/// An event of Windows' that ends a wait.
struct Wake(HANDLE);

// SAFETY: it is made to be set from one thread and waited for on another.
unsafe impl Send for Wake {}
// SAFETY: as above.
unsafe impl Sync for Wake {}

impl Wake {
    fn new() -> Self {
        // SAFETY: it has no name and is closed when this is dropped.
        let event = unsafe { CreateEventW(None, false, false, None) };
        Self(event.expect("Windows has room for one more event"))
    }

    fn set(&self) {
        // SAFETY: the event is there as long as this is.
        let _ = unsafe { SetEvent(self.0) };
    }

    /// Until it is set, one of the devices is due or the time is over.
    fn wait(&self, due: &[&wasapi::Handle], time: Duration) {
        let due = due.iter().map(|due| HANDLE(due.as_handle().0));
        let all: Vec<HANDLE> = std::iter::once(self.0).chain(due).collect();
        // SAFETY: all of them are open for as long as this borrows them.
        unsafe { WaitForMultipleObjects(&all, false, time.as_millis() as u32) };
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        // SAFETY: nobody waits for it any more.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The devices that Windows' settings choose now.
pub struct Chosen {
    pub hears: Device,
    /// None where nothing is to be played.
    pub plays: Option<Device>,
}

impl Chosen {
    /// An error in words for the user.
    pub fn now(aloud: bool) -> Result<Self, Wording> {
        let all = DeviceEnumerator::new().map_err(|error| said(&error))?;
        let find = |way, lacks: &str| {
            let device = all.get_default_device(way);
            device.map_err(|error| match code(&error) == ERROR_NOT_FOUND.to_hresult() {
                true => say!(lacks),
                false => said(&error),
            })
        };
        let plays = aloud.then(|| find(Direction::Render, "sound.no_speakers"));
        Ok(Self {
            hears: find(Direction::Capture, "sound.no_microphone_windows")?,
            plays: plays.transpose()?,
        })
    }

    fn ids(&self) -> [Option<String>; 2] {
        [Some(&self.hears), self.plays.as_ref()].map(|one| one?.get_id().ok())
    }
}

/// The two of them, open.
struct Pair {
    ids: [Option<String>; 2],
    microphone: Microphone,
    speakers: Option<Speakers>,
    /// The app has to take the echo out: Windows does not.
    cancels: bool,
}

impl Pair {
    fn open(chosen: &Chosen) -> Result<Self, WasapiError> {
        let without = chosen.plays.as_ref().and_then(|plays| {
            // A driver that fails at it has none.
            Microphone::without(&chosen.hears, plays).ok().flatten()
        });
        Ok(Self {
            ids: chosen.ids(),
            cancels: chosen.plays.is_some() && without.is_none(),
            microphone: match without {
                Some(microphone) => microphone,
                None => Microphone::open(&chosen.hears)?,
            },
            speakers: chosen.plays.as_ref().map(Speakers::open).transpose()?,
        })
    }
}

/// What the thread of the devices has from the others.
struct Shared {
    aloud: bool,
    playback: Playback,
    /// Whether the microphone is muted, and since when.
    muted: Mutex<(bool, Micros)>,
    wake: Wake,
    stopped: AtomicBool,
    /// Windows' settings may name other devices now.
    changed: AtomicBool,
}

impl Shared {
    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Has the thread hear of it when another device is chosen, by the user or because one came or
    /// went.
    fn watch(self: &Arc<Self>) -> Result<DeviceEventRegistration, WasapiError> {
        let mut hears = DeviceEventCallbacks::new();
        let shared = self.clone();
        hears.set_default_device_callback(move |_, role, _| {
            if role == Role::Console {
                shared.changed.store(true, Ordering::Release);
                shared.wake.set();
            }
        });
        DeviceEnumerator::new()?.register_notification_callback(hears)
    }

    /// Hears and plays until it is stopped or other devices are chosen; an error, in words for the
    /// user, when one of them stopped by itself. `began` is called once both are at work.
    fn work(&self, pair: &Pair, tell: &Tell, began: impl FnOnce()) -> Result<(), Wording> {
        let said = |error| said(&error);
        let (muted, _) = *self.muted.lock().expect("no holder panics");
        let echo = pair.cancels.then(Echo::default);
        let mut capture = Capture::new(self.playback.clone(), echo, muted);
        let speakers = pair.speakers.as_ref();
        if let Some(speakers) = speakers {
            let filled = speakers.fill(&self.playback, |given| capture.played(given));
            filled.map_err(said)?;
            speakers.start().map_err(said)?;
        }
        pair.microphone.start().map_err(said)?;
        began();
        let due: Vec<&wasapi::Handle> = std::iter::once(&pair.microphone.due)
            .chain(speakers.map(|speakers| &speakers.due))
            .collect();
        let mut gave: Option<Instant> = None;
        while !self.is_stopped() {
            self.wake.wait(&due, SILENT);
            if self.changed.swap(false, Ordering::AcqRel) {
                let now = Chosen::now(self.aloud).map(|now| now.ids());
                if now.as_ref() != Ok(&pair.ids) {
                    return Ok(());
                }
            }
            // First what is played: it is heard after that.
            if let Some(speakers) = speakers {
                let filled = speakers.fill(&self.playback, |given| capture.played(given));
                filled.map_err(said)?;
            }
            let (muted, at) = *self.muted.lock().expect("no holder panics");
            capture.mute(muted, at);
            let read = pair.microphone.read(|samples, at| {
                gave = Some(Instant::now());
                let heard = capture.captured(samples, at);
                if muted {
                    tell(Sound::Unheard);
                }
                for speaking in heard.speaking {
                    tell(Sound::Speaking(speaking));
                }
                for chunk in heard.chunks {
                    tell(Sound::Chunk(chunk));
                }
            });
            read.map_err(said)?;
            if gave.is_some_and(|last| last.elapsed() >= SILENT) {
                return Err(say!("sound.gone"));
            }
        }
        Ok(())
    }

    /// The whole of it, on a thread of its own: opening a device can take seconds.
    fn run(self: &Arc<Self>, tell: &Tell) {
        let _ = wasapi::initialize_mta();
        // SAFETY: it asks Windows to give this thread its time as it does to sound, which is over
        // with the thread.
        let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut 0) };
        // Without it a device that goes is still noticed, by its stream.
        let _registered = self.watch();
        let mut reopen = Reopen::default();
        while !self.is_stopped() {
            let chosen = Chosen::now(self.aloud);
            let pair = chosen.and_then(|chosen| Pair::open(&chosen).map_err(|error| said(&error)));
            let ended = pair.and_then(|pair| {
                let began = || reopen.opened(awake()).into_iter().for_each(tell);
                self.work(&pair, tell, began)
            });
            if self.is_stopped() {
                return;
            }
            if let Some(sound) = reopen.ended(ended.err(), awake()) {
                let over = matches!(sound, Sound::Failed(_));
                tell(sound);
                if over {
                    return;
                }
            }
            let end = Instant::now() + SETTLE;
            while !self.is_stopped() && Instant::now() < end {
                self.wake
                    .wait(&[], end.saturating_duration_since(Instant::now()));
            }
        }
    }
}

/// Live's devices on this computer.
pub struct Devices {
    aloud: bool,
    open: Option<Arc<Shared>>,
}

impl Devices {
    /// Without `aloud` nothing is played, and no speakers are needed.
    pub fn new(aloud: bool) -> Self {
        Self { aloud, open: None }
    }
}

impl Audio for Devices {
    fn start(&mut self, tell: Tell) -> Result<(), Wording> {
        // Windows would hand over silence.
        if !system::hears() {
            return Err(say!("sound.not_let"));
        }
        let shared = Arc::new(Shared {
            aloud: self.aloud,
            playback: Playback::default(),
            muted: Mutex::default(),
            wake: Wake::new(),
            stopped: AtomicBool::new(false),
            changed: AtomicBool::new(false),
        });
        self.open = Some(shared.clone());
        std::thread::spawn(move || shared.run(&tell));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(open) = self.open.take() {
            open.stopped.store(true, Ordering::Release);
            open.wake.set();
        }
    }

    fn mute(&mut self, muted: bool) {
        if let Some(open) = &self.open {
            *open.muted.lock().expect("no holder panics") = (muted, now());
        }
    }

    fn play(&mut self, pcm: &[u8]) {
        if let Some(open) = &self.open {
            open.playback.enqueue(pcm);
        }
    }

    fn hush(&mut self) {
        if let Some(open) = &self.open {
            open.playback.hush();
        }
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.stop();
    }
}
