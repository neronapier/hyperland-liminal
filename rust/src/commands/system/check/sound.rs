//! One note on each side. The recordings of the system say it in English.
use crate::util::*;
use std::{
    process::{Command, Stdio},
    time::Duration,
};

const RATE: u32 = 48_000;

pub fn play() -> Res<i32> {
    // The silent output that the system puts when there is no other: it would play, and nobody would hear it.
    if output("pactl", &["get-default-sink"]).unwrap_or_default().contains("auto_null") {
        return Err(tr("The sound could not be played."));
    }
    let volume = output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]).unwrap_or_default();
    if silent(&volume) {
        return Err(tr("The sound is muted or at zero. Turn it up and press again."));
    }
    let mut c = Command::new("pw-play");
    c.arg("/proc/self/fd/0").stdin(input(&notes())?).stdout(Stdio::null()).stderr(Stdio::null());
    let done = run_for(Duration::from_secs(12), &mut c)?;
    if done.status.success() { Ok(0) } else { Err(tr("The sound could not be played.")) }
}

/// `Volume: 0.40 [MUTED]`
fn silent(volume: &str) -> bool {
    volume.contains("MUTED") || volume.split_whitespace().nth(1).and_then(|n| n.parse::<f64>().ok()).is_some_and(|v| v < 0.01)
}

/// A WAV of two channels: a note on the left, a pause and a higher one on the right.
fn notes() -> Vec<u8> {
    let long = RATE * 9 / 10;
    let mut sound: Vec<u8> = vec![];
    for (side, tone) in [(0, 440.0), (1, 660.0)] {
        for i in 0..long + RATE / 3 {
            let t = f64::from(i) / f64::from(RATE);
            let left = f64::from(long.saturating_sub(i)) / f64::from(RATE);
            // It comes in and goes out little by little, without a click.
            let loud = (t / 0.02).min(1.0) * (left / 0.25).min(1.0) * 0.3;
            let s = ((t * tone * std::f64::consts::TAU).sin() * loud * f64::from(i16::MAX)) as i16;
            for channel in 0..2 {
                sound.extend((if channel == side { s } else { 0 }).to_le_bytes());
            }
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend((36 + sound.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]);
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 4).to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend((sound.len() as u32).to_le_bytes());
    out.extend(sound);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_side_in_its_turn() {
        let wav = notes();
        let samples: Vec<i16> = wav[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let loud = |half: &[i16], side: usize| half.iter().skip(side).step_by(2).map(|s| s.unsigned_abs()).max().unwrap() > 5000;
        let (first, second) = samples.split_at(samples.len() / 2);
        assert_eq!([loud(first, 0), loud(first, 1), loud(second, 0), loud(second, 1)], [true, false, false, true]);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
    }

    #[test]
    fn whether_it_can_be_heard() {
        assert!(silent("Volume: 0.40 [MUTED]") && silent("Volume: 0.00") && !silent("Volume: 0.40") && !silent(""));
    }
}
