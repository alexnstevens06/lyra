//! MPRIS via souvlaki, so GNOME media keys and the shell player see Lyra.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};

enum Command {
    Metadata {
        title: String,
        artist: String,
        album: String,
        art: String,
        duration: Duration,
    },
    Playback {
        playing: bool,
        progress: Duration,
    },
    Volume(f64),
    Stopped,
}

pub(crate) enum Transport {
    Playing,
    Paused,
}

pub(crate) struct Mpris {
    tx: Sender<Command>,
    events: Receiver<MediaControlEvent>,
    _thread: JoinHandle<()>,
}

impl Mpris {
    pub(crate) fn start() -> Result<Self, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::sync_channel(32);
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("lyra-mpris".to_owned())
            .spawn(move || mpris_thread(cmd_rx, event_tx, ready_tx))
            .expect("the mpris thread name is valid");
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx: cmd_tx,
                events: event_rx,
                _thread: handle,
            }),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn set_metadata(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        art: &str,
        duration: Duration,
    ) {
        let _ = self.tx.send(Command::Metadata {
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            art: art.to_owned(),
            duration,
        });
    }

    pub(crate) fn set_playback(&self, transport: &Transport, progress: Duration) {
        let playing = matches!(transport, Transport::Playing);
        let _ = self.tx.send(Command::Playback { playing, progress });
    }

    pub(crate) fn set_volume(&self, volume: f64) {
        let _ = self.tx.send(Command::Volume(volume));
    }

    pub(crate) fn stopped(&self) {
        let _ = self.tx.send(Command::Stopped);
    }

    pub(crate) fn poll(&self) -> Vec<MediaControlEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }
}

type Ready = Sender<Result<(), String>>;

#[expect(
    clippy::needless_pass_by_value,
    reason = "the thread owns the channels for its whole life"
)]
fn mpris_thread(
    commands: Receiver<Command>,
    events: mpsc::SyncSender<MediaControlEvent>,
    ready: Ready,
) {
    let config = PlatformConfig {
        dbus_name: "lyra",
        display_name: "Lyra",
        hwnd: None,
    };
    let mut controls = match MediaControls::new(config) {
        Ok(controls) => controls,
        Err(error) => {
            let _ = ready.send(Err(error.to_string()));
            return;
        }
    };
    if let Err(error) = controls.attach(move |event| {
        let _ = events.try_send(event);
    }) {
        let _ = ready.send(Err(error.to_string()));
        return;
    }
    let _ = ready.send(Ok(()));

    while let Ok(command) = commands.recv() {
        match command {
            Command::Metadata {
                title,
                artist,
                album,
                art,
                duration,
            } => {
                let meta = OwnedMeta {
                    title,
                    artist,
                    album,
                    art,
                    duration,
                };
                publish_metadata(&mut controls, &meta);
            }
            Command::Playback { playing, progress } => {
                let playback = if playing {
                    MediaPlayback::Playing {
                        progress: Some(MediaPosition(progress)),
                    }
                } else {
                    MediaPlayback::Paused {
                        progress: Some(MediaPosition(progress)),
                    }
                };
                if let Err(error) = controls.set_playback(playback) {
                    tracing::debug!(%error, "mpris playback update failed");
                }
            }
            Command::Volume(volume) => {
                if let Err(error) = controls.set_volume(volume) {
                    tracing::debug!(%error, "mpris volume update failed");
                }
            }
            Command::Stopped => {
                if let Err(error) = controls.set_playback(MediaPlayback::Stopped) {
                    tracing::debug!(%error, "mpris stop failed");
                }
            }
        }
    }
}

struct OwnedMeta {
    title: String,
    artist: String,
    album: String,
    art: String,
    duration: Duration,
}

fn publish_metadata(controls: &mut MediaControls, meta: &OwnedMeta) {
    let cover = if meta.art.is_empty() {
        None
    } else {
        Some(meta.art.as_str())
    };
    let metadata = MediaMetadata {
        title: Some(meta.title.as_str()),
        artist: Some(meta.artist.as_str()),
        album: Some(meta.album.as_str()),
        cover_url: cover,
        duration: Some(meta.duration),
    };
    if let Err(error) = controls.set_metadata(metadata) {
        tracing::debug!(%error, "mpris metadata update failed");
    }
}
