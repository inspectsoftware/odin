use std::sync::{Arc, OnceLock};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Result;

use crate::com::Com;
use crate::synth::{RATE, render, render_sample};
use crate::{Kind, Pack};

const CHANNELS: usize = 2;
const WAITING_ORDERS: usize = 16;
const VOICES: usize = 24;
const REST: usize = RATE as usize * 2;
const BUFFER: i64 = 200_000;
const STALLED: u32 = 1000;
const FLOAT_SAMPLES: u16 = 3;

#[derive(Clone)]
enum What {
    Made(Pack, Kind),
    Sample(Pack),
    Own(Arc<[f32]>),
}

#[derive(Clone)]
struct Order {
    what: What,
    gain: f32,
}

struct Voice {
    sound: Arc<[f32]>,
    at: usize,
    gain: f32,
    is_sample: bool,
}

#[derive(Default)]
struct Mixer {
    voices: Vec<Voice>,
    silent: usize,
}

impl Mixer {
    fn add(&mut self, order: Order, seed: u64) {
        let is_sample = matches!(order.what, What::Sample(_));
        let sound = match order.what {
            What::Made(pack, kind) => render(pack, kind, seed).into(),
            What::Sample(pack) => render_sample(pack, seed).into(),
            What::Own(sound) => sound,
        };
        self.voices.retain(|voice| !(is_sample && voice.is_sample));
        if self.voices.len() >= VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { sound, at: 0, gain: order.gain, is_sample });
    }

    fn fill(&mut self, out: &mut [f32]) {
        let frames = out.len() / CHANNELS;
        self.silent = if self.voices.is_empty() { self.silent.saturating_add(frames) } else { 0 };
        for frame in out.chunks_mut(CHANNELS) {
            let mut sum = 0.0;
            for voice in &mut self.voices {
                sum += voice.sound.get(voice.at).map_or(0.0, |value| value * voice.gain);
                voice.at += 1;
            }
            frame.fill(sum.clamp(-1.0, 1.0));
        }
        self.voices.retain(|voice| voice.at < voice.sound.len());
    }

    fn rested(&self) -> bool {
        self.silent >= REST
    }
}

trait Output {
    fn play(&mut self, mixer: &mut Mixer) -> bool;
}

struct Speaker {
    client: IAudioClient,
    writer: IAudioRenderClient,
    ready: Event,
    frames: u32,
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn format() -> WAVEFORMATEX {
    let frame = (CHANNELS * size_of::<f32>()) as u16;
    WAVEFORMATEX {
        wFormatTag: FLOAT_SAMPLES,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * u32::from(frame),
        nBlockAlign: frame,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

impl Speaker {
    fn open() -> Result<Self> {
        let flags =
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &format(), None)?;
            let ready = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(ready.0)?;
            let speaker = Self { writer: client.GetService()?, frames: client.GetBufferSize()?, client, ready };
            speaker.client.Start()?;
            Ok(speaker)
        }
    }

    fn write(&self, mixer: &mut Mixer) -> Result<()> {
        unsafe {
            let free = self.frames.saturating_sub(self.client.GetCurrentPadding()?);
            if free == 0 {
                return Ok(());
            }
            let place = self.writer.GetBuffer(free)?;
            mixer.fill(std::slice::from_raw_parts_mut(place.cast::<f32>(), free as usize * CHANNELS));
            self.writer.ReleaseBuffer(free, 0)
        }
    }
}

impl Output for Speaker {
    fn play(&mut self, mixer: &mut Mixer) -> bool {
        let woken = unsafe { WaitForSingleObject(self.ready.0, STALLED) } == WAIT_OBJECT_0;
        woken && self.write(mixer).is_ok()
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

fn serve<O: Output>(orders: &Receiver<Order>, mut open: impl FnMut() -> Option<O>) {
    let mut seeds = 0..;
    let mut add = |mixer: &mut Mixer, order| mixer.add(order, seeds.next().unwrap_or_default());
    while let Ok(order) = orders.recv() {
        let mut mixer = Mixer::default();
        add(&mut mixer, order);
        let output = open();
        while orders.try_recv().is_ok() {}
        let Some(mut output) = output else { continue };
        while !mixer.rested() && output.play(&mut mixer) {
            loop {
                match orders.try_recv() {
                    Ok(order) => add(&mut mixer, order),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
        }
    }
}

fn start_thread() -> Option<SyncSender<Order>> {
    let (sender, orders) = sync_channel(WAITING_ORDERS);
    let work = move || {
        let _com = Com::enter(COINIT_MULTITHREADED);
        serve(&orders, || Speaker::open().ok());
    };
    std::thread::Builder::new().name("sounds".into()).spawn(work).ok().map(|_| sender)
}

#[derive(Default)]
pub struct SoundPlayer {
    orders: OnceLock<Option<SyncSender<Order>>>,
}

impl SoundPlayer {
    pub fn play(&self, pack: Pack, kind: Kind, volume: u8) {
        self.order(What::Made(pack, kind), volume);
    }

    pub fn play_own(&self, sound: Arc<[f32]>, volume: u8) {
        self.order(What::Own(sound), volume);
    }

    pub fn play_sample(&self, pack: Pack, volume: u8) {
        self.order(What::Sample(pack), volume);
    }

    fn order(&self, what: What, volume: u8) {
        let gain = gain(volume);
        if gain > 0.0
            && let Some(orders) = self.orders.get_or_init(start_thread)
        {
            let _ = orders.try_send(Order { what, gain });
        }
    }
}

fn gain(volume: u8) -> f32 {
    (f32::from(volume.min(100)) / 100.0).powf(1.6)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use super::*;

    const CLICK: Order = Order { what: What::Made(Pack::Raven, Kind::Click), gain: 0.5 };
    const SAMPLE: Order = Order { what: What::Sample(Pack::Raven), gain: 0.5 };

    #[test]
    fn volume_follows_the_ear() {
        assert_eq!((gain(0), gain(100), gain(255)), (0.0, 1.0, 1.0));
        assert!((gain(40) - 0.2308).abs() < 0.001);
    }

    #[test]
    fn sounds_overlap_and_are_never_louder_than_full() {
        let mut mixer = Mixer::default();
        for seed in 0..100 {
            mixer.add(Order { gain: 1.0, ..CLICK }, seed);
        }
        assert_eq!(mixer.voices.len(), VOICES);
        let mut out = vec![9.0; 960];
        mixer.fill(&mut out);
        assert!(out.iter().all(|value| (-1.0..=1.0).contains(value)));
        assert!(out.chunks(2).all(|frame| frame[0] == frame[1]));
        assert!(out.iter().any(|value| value.abs() > 0.5));
        for _ in 0..10 {
            mixer.fill(&mut out);
        }
        assert!(mixer.voices.is_empty() && out.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn a_new_sample_cuts_the_old_one_and_nothing_else() {
        let mut mixer = Mixer::default();
        for (seed, order) in [CLICK, SAMPLE, SAMPLE].into_iter().enumerate() {
            mixer.add(order, seed as u64);
        }
        assert_eq!(mixer.voices.iter().map(|voice| voice.is_sample).collect::<Vec<_>>(), [false, true]);
    }

    struct Tape<F>(F);

    impl<F: FnMut() -> bool> Output for Tape<F> {
        fn play(&mut self, mixer: &mut Mixer) -> bool {
            mixer.fill(&mut [0.0; 960]);
            (self.0)()
        }
    }

    struct HangUp<'a>(&'a RefCell<Option<SyncSender<Order>>>);

    impl Drop for HangUp<'_> {
        fn drop(&mut self) {
            self.0.take();
        }
    }

    #[test]
    fn the_device_is_let_go_two_seconds_after_the_last_sound() {
        let (sender, orders) = sync_channel(4);
        let (blocks, opened) = (Cell::new(0), Cell::new(0));
        for _ in 0..3 {
            sender.send(CLICK).unwrap();
        }
        let sender = RefCell::new(Some(sender));
        serve(&orders, || {
            opened.set(opened.get() + 1);
            let released = HangUp(&sender);
            let (sender, blocks) = (&sender, &blocks);
            Some(Tape(move || {
                let _held = &released;
                blocks.set(blocks.get() + 1);
                if blocks.get() == 150 {
                    sender.borrow().iter().for_each(|orders| orders.send(CLICK).unwrap());
                }
                blocks.get() < 1000
            }))
        });
        assert_eq!((opened.get(), blocks.get()), (1, 354));
    }

    #[test]
    fn without_a_device_or_with_a_broken_one_the_next_sound_tries_again() {
        let (sender, orders) = sync_channel(4);
        let (tell, opened) = sync_channel(64);
        let thread = std::thread::spawn(move || {
            let mut tries = 0;
            serve(&orders, || {
                tries += 1;
                tell.send(tries).unwrap();
                (tries % 2 == 0).then_some(Tape(|| false))
            });
        });
        let mut tries = 0;
        while tries < 4 {
            let _ = sender.try_send(CLICK);
            tries = opened.recv_timeout(Duration::from_millis(20)).unwrap_or(tries);
        }
        drop(sender);
        thread.join().unwrap();
    }

    #[test]
    #[ignore = "opens the real device, in silence"]
    fn the_real_device_opens_and_takes_silence() {
        let _com = Com::enter(COINIT_MULTITHREADED);
        let mut speaker = Speaker::open().unwrap();
        let mut mixer = Mixer::default();
        while mixer.silent < RATE as usize / 4 {
            assert!(speaker.play(&mut mixer));
        }
    }
}
