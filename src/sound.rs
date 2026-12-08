//! Pure-Rust synthetic PCM WAV chimes played via Windows PlaySoundW (SND_MEMORY | SND_ASYNC).
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy)]
pub enum SoundKind {
    WinClose,
    LossClose,
    ScalpWarn,
    GuardLock,
}

fn synth_wav(notes: &[(f64, f64)], volume: f64) -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let total_secs: f64 = notes.iter().map(|(_, d)| *d).sum();
    let total_samples = (total_secs * sample_rate as f64) as usize;
    let mut pcm: Vec<i16> = Vec::with_capacity(total_samples);

    for &(freq, dur) in notes {
        let n = (dur * sample_rate as f64) as usize;
        for i in 0..n {
            let t = i as f64 / sample_rate as f64;
            let env = if i < 200 {
                i as f64 / 200.0
            } else {
                ((1.0 - (i as f64 / n as f64)).max(0.0)).powf(1.8)
            };
            let s = if freq > 0.0 {
                (2.0 * std::f64::consts::PI * freq * t).sin() * env * volume
            } else {
                0.0
            };
            pcm.push((s * 32767.0).clamp(-32767.0, 32767.0) as i16);
        }
    }

    let data_bytes = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    wav
}

fn wav_for(kind: SoundKind) -> &'static [u8] {
    static WIN: OnceLock<Vec<u8>> = OnceLock::new();
    static LOSS: OnceLock<Vec<u8>> = OnceLock::new();
    static WARN: OnceLock<Vec<u8>> = OnceLock::new();
    static LOCK: OnceLock<Vec<u8>> = OnceLock::new();

    match kind {
        SoundKind::WinClose => WIN.get_or_init(|| synth_wav(&[(880.0, 0.11), (1318.5, 0.22)], 0.28)),
        SoundKind::LossClose => LOSS.get_or_init(|| synth_wav(&[(587.3, 0.13), (392.0, 0.25)], 0.28)),
        SoundKind::ScalpWarn => {
            WARN.get_or_init(|| synth_wav(&[(740.0, 0.09), (0.0, 0.05), (740.0, 0.12)], 0.24))
        }
        SoundKind::GuardLock => {
            LOCK.get_or_init(|| synth_wav(&[(523.25, 0.10), (392.0, 0.10), (329.63, 0.26)], 0.30))
        }
    }
}

pub fn play(kind: SoundKind, enabled: bool) {
    if !enabled {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        let bytes = wav_for(kind);
        unsafe {
            PlaySoundW(
                bytes.as_ptr() as *const u16,
                std::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
}
