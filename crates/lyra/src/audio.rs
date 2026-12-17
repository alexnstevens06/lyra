//! Local playback. Symphonia decodes the file; cpal writes it to the system device.
//!
//! The output stream stays on this thread. Rodio's stream handle is not the thing
//! the UI should share across threads.

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rodio::Source;
use rodio::{Decoder, OutputStream, Sink};

const IDLE: u8 = 0;
const PLAYING: u8 = 1;
const PAUSED: u8 = 2;
const ENDED: u8 = 3;
const FAILED: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Idle,
    Playing,
    Paused,
    Ended,
    Failed,
}

impl Phase {
    fn from_bits(bits: u8) -> Self {
        match bits {
            PLAYING => Self::Playing,
            PAUSED => Self::Paused,
            ENDED => Self::Ended,
            FAILED => Self::Failed,
            _ => Self::Idle,
        }
    }
}

struct Snap {
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    phase: AtomicU8,
    handoff: AtomicU8,
    error: Mutex<String>,
}

enum Command {
    Play {
        path: PathBuf,
        volume: f32,
        hint: Duration,
    },
    Pause,
    Resume,
    Seek(Duration),
    Volume(f32),
    /// Queue the next file on the current sink so it starts when this one ends.
    Append {
        path: PathBuf,
        hint: Duration,
    },
    Stop,
}

pub(crate) struct Player {
    tx: Sender<Command>,
    snap: Arc<Snap>,
    _thread: JoinHandle<()>,
}

impl Player {
    pub(crate) fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let snap = Arc::new(Snap {
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            phase: AtomicU8::new(IDLE),
            handoff: AtomicU8::new(0),
            error: Mutex::new(String::new()),
        });
        let thread_snap = Arc::clone(&snap);
        let handle = thread::Builder::new()
            .name("lyra-audio".to_owned())
            .spawn(move || audio_thread(rx, thread_snap))
            .expect("the audio thread name is valid");
        Self {
            tx,
            snap,
            _thread: handle,
        }
    }

    pub(crate) fn play_file(&self, path: PathBuf, volume: f32, hint: Duration) {
        self.snap.phase.store(PLAYING, Ordering::Relaxed);
        self.snap.position_ms.store(0, Ordering::Relaxed);
        self.snap.handoff.store(0, Ordering::Relaxed);
        let _ = self.tx.send(Command::Play { path, volume, hint });
    }

    /// Appends a decoded file behind the one that is playing.
    pub(crate) fn append_file(&self, path: PathBuf, hint: Duration) {
        let _ = self.tx.send(Command::Append { path, hint });
    }

    /// Reports whether the sink moved from the current file to an appended one.
    pub(crate) fn take_handoff(&self) -> bool {
        self.snap.handoff.swap(0, Ordering::Relaxed) == 1
    }

    pub(crate) fn pause(&self) {
        if self.phase() == Phase::Playing {
            self.snap.phase.store(PAUSED, Ordering::Relaxed);
            let _ = self.tx.send(Command::Pause);
        }
    }

    pub(crate) fn resume(&self) {
        if self.phase() == Phase::Paused {
            self.snap.phase.store(PLAYING, Ordering::Relaxed);
            let _ = self.tx.send(Command::Resume);
        }
    }

    pub(crate) fn seek(&self, position: Duration) {
        self.snap
            .position_ms
            .store(millis(position), Ordering::Relaxed);
        let _ = self.tx.send(Command::Seek(position));
    }

    pub(crate) fn set_volume(&self, volume: f32) {
        let _ = self.tx.send(Command::Volume(volume));
    }

    pub(crate) fn stop(&self) {
        self.snap.phase.store(IDLE, Ordering::Relaxed);
        let _ = self.tx.send(Command::Stop);
    }

    pub(crate) fn phase(&self) -> Phase {
        Phase::from_bits(self.snap.phase.load(Ordering::Relaxed))
    }

    pub(crate) fn position(&self) -> Duration {
        Duration::from_millis(self.snap.position_ms.load(Ordering::Relaxed))
    }

    pub(crate) fn duration(&self) -> Duration {
        Duration::from_millis(self.snap.duration_ms.load(Ordering::Relaxed))
    }

    pub(crate) fn error(&self) -> String {
        self.snap
            .error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the thread owns the command channel and the playback snapshot"
)]
#[expect(
    clippy::too_many_lines,
    reason = "playback, seek, and the queued handoff share one device loop"
)]
fn audio_thread(rx: Receiver<Command>, snap: Arc<Snap>) {
    let mut engine: Option<Engine> = None;
    #[expect(
        unused_assignments,
        reason = "the first play or volume command sets this before it is read"
    )]
    let mut volume = 0.85_f32;
    let mut paused = false;
    let mut saw_audio = false;
    let mut queued = false;
    let mut saw_queue = false;
    let mut pending_ms = 0_u64;

    loop {
        let command = match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        if let Some(command) = command {
            match command {
                Command::Play {
                    path,
                    volume: next_volume,
                    hint,
                } => {
                    volume = next_volume;
                    paused = false;
                    saw_audio = false;
                    queued = false;
                    saw_queue = false;
                    match play_path(&mut engine, &path, volume, hint) {
                        Ok(duration) => {
                            snap.duration_ms.store(millis(duration), Ordering::Relaxed);
                            snap.position_ms.store(0, Ordering::Relaxed);
                            set_error(&snap, String::new());
                            snap.phase.store(PLAYING, Ordering::Relaxed);
                        }
                        Err(error) => {
                            let _ = std::fs::remove_file(&path);
                            fail(&snap, error);
                        }
                    }
                }
                Command::Pause => {
                    paused = true;
                    if let Some(engine) = engine.as_ref() {
                        engine.sink.pause();
                    }
                    snap.phase.store(PAUSED, Ordering::Relaxed);
                }
                Command::Resume => {
                    paused = false;
                    if let Some(engine) = engine.as_ref() {
                        engine.sink.play();
                    }
                    snap.phase.store(PLAYING, Ordering::Relaxed);
                }
                Command::Seek(position) => {
                    if let Some(engine) = engine.as_ref() {
                        if let Err(error) = engine.sink.try_seek(position) {
                            tracing::warn!(%error, "seek failed");
                        }
                    }
                    snap.position_ms.store(millis(position), Ordering::Relaxed);
                }
                Command::Append { path, hint } => match queue_path(engine.as_mut(), &path, hint) {
                    Ok(duration) => {
                        pending_ms = millis(duration);
                        queued = true;
                        saw_queue = false;
                    }
                    Err(error) => tracing::warn!(%error, "could not queue the next track"),
                },
                Command::Volume(next) => {
                    volume = next;
                    if let Some(engine) = engine.as_ref() {
                        engine.sink.set_volume(volume);
                    }
                }
                Command::Stop => {
                    engine = None;
                    saw_audio = false;
                    paused = false;
                    queued = false;
                    saw_queue = false;
                    snap.position_ms.store(0, Ordering::Relaxed);
                    snap.phase.store(IDLE, Ordering::Relaxed);
                }
            }
        }

        if let Some(engine) = engine.as_ref() {
            if queued {
                let waiting = engine.sink.len();
                if waiting >= 2 {
                    saw_queue = true;
                } else if saw_queue {
                    queued = false;
                    saw_queue = false;
                    snap.duration_ms.store(pending_ms, Ordering::Relaxed);
                    snap.handoff.store(1, Ordering::Relaxed);
                }
            }
            let position = engine.sink.get_pos();
            snap.position_ms.store(millis(position), Ordering::Relaxed);
            if engine.sink.empty() {
                if saw_audio && !paused {
                    snap.phase.store(ENDED, Ordering::Relaxed);
                    saw_audio = false;
                }
            } else {
                saw_audio = true;
            }
        }
    }
}

struct Engine {
    stream: OutputStream,
    sink: Sink,
}

fn queue_path(
    engine: Option<&mut Engine>,
    path: &std::path::Path,
    hint: Duration,
) -> Result<Duration, String> {
    let Some(engine) = engine else {
        return Err("nothing is playing".to_owned());
    };
    if engine.sink.empty() {
        return Err("the current track already ended".to_owned());
    }
    let (decoder, duration) = decode(path, hint)?;
    engine.sink.append(decoder);
    Ok(duration)
}

fn decode(
    path: &std::path::Path,
    hint: Duration,
) -> Result<(Decoder<BufReader<File>>, Duration), String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let decoder = Decoder::try_from(BufReader::new(file)).map_err(|error| error.to_string())?;
    let reported = decoder.total_duration().unwrap_or(Duration::ZERO);
    let duration = if reported.is_zero() { hint } else { reported };
    Ok((decoder, duration))
}

fn play_path(
    engine: &mut Option<Engine>,
    path: &std::path::Path,
    volume: f32,
    hint: Duration,
) -> Result<Duration, String> {
    if engine.is_none() {
        let stream = rodio::OutputStreamBuilder::open_default_stream()
            .map_err(|error| format!("no audio device: {error}"))?;
        let sink = Sink::connect_new(stream.mixer());
        *engine = Some(Engine { stream, sink });
    }
    let playback = engine.as_mut().expect("the engine was just opened");
    let (decoder, duration) = decode(path, hint)?;
    install(&playback.stream, &mut playback.sink, decoder, volume);
    Ok(duration)
}

fn install(stream: &OutputStream, slot: &mut Sink, decoder: Decoder<BufReader<File>>, volume: f32) {
    let sink = Sink::connect_new(stream.mixer());
    sink.set_volume(volume);
    sink.append(decoder);
    sink.play();
    *slot = sink;
}

fn fail(snap: &Snap, message: String) {
    set_error(snap, message);
    snap.phase.store(FAILED, Ordering::Relaxed);
}

fn set_error(snap: &Snap, message: String) {
    *snap
        .error
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = message;
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{Phase, Player};
    use std::io::Write;
    use std::time::Duration;

    #[test]
    fn plays_a_short_tone_when_a_device_is_present() {
        let path = std::env::temp_dir().join("lyra-tone.wav");
        write_square_wave(&path).expect("the tone file should be written");
        let player = Player::spawn();
        player.play_file(path, 0.4, Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(800));
        let phase = player.phase();
        if phase == Phase::Failed && player.error().contains("no audio device") {
            return;
        }
        assert!(
            phase == Phase::Playing || phase == Phase::Ended,
            "position {:?} phase {phase:?} {}",
            player.position(),
            player.error()
        );
    }

    fn write_square_wave(path: &std::path::Path) -> std::io::Result<()> {
        let sample_rate = 44_100_u32;
        let samples = sample_rate;
        let data_len = samples * 2;
        let mut file = std::fs::File::create(path)?;
        file.write_all(b"RIFF")?;
        file.write_all(&(36 + data_len).to_le_bytes())?;
        file.write_all(b"WAVEfmt ")?;
        file.write_all(&16_u32.to_le_bytes())?;
        file.write_all(&1_u16.to_le_bytes())?;
        file.write_all(&1_u16.to_le_bytes())?;
        file.write_all(&sample_rate.to_le_bytes())?;
        file.write_all(&(sample_rate * 2).to_le_bytes())?;
        file.write_all(&2_u16.to_le_bytes())?;
        file.write_all(&16_u16.to_le_bytes())?;
        file.write_all(b"data")?;
        file.write_all(&data_len.to_le_bytes())?;
        for index in 0..samples {
            let sample: i16 = if (index / 50).is_multiple_of(2) {
                7000
            } else {
                -7000
            };
            file.write_all(&sample.to_le_bytes())?;
        }
        Ok(())
    }
}
