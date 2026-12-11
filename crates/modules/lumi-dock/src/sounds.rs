use windows::{
    Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYSTEM},
    core::PCWSTR,
};

const OPENED: &[u8] = include_bytes!("../assets/opened.wav");
const REMOVED: &[u8] = include_bytes!("../assets/removed.wav");

fn play(wave: &'static [u8]) {
    // Async memory playback retains the address until playback finishes.
    let _ = unsafe {
        PlaySoundW(
            PCWSTR(wave.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM,
        )
    };
}

pub(crate) fn opened() {
    play(OPENED);
}

pub(crate) fn removed() {
    play(REMOVED);
}
