//! Replay post-VAD WAVs through the app's streaming engine, without a microphone.
//! JSON lines contain transcripts. Keep the output private.
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{env, io, time::Instant};
use transcribe_cpp::{Model, RunOptions, SessionOptions, StreamOptions};

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let path = args
        .next()
        .context("expected MODEL.gguf [language] [threads]")?;
    let language = args.next().unwrap_or_else(|| "en".to_owned());
    let threads = args.next().unwrap_or_default();
    let n_threads = if threads.is_empty() {
        0
    } else {
        threads.parse()?
    };
    ensure!(n_threads >= 0 && args.next().is_none(), "invalid arguments");
    transcribe_cpp::init_backends_default()?;
    let model = Model::load(path)?;
    let mut session = model.session_with(&SessionOptions {
        n_threads,
        ..Default::default()
    })?;
    eprintln!("{} on {}", model.variant(), model.backend());
    let run = RunOptions {
        language: Some(language),
        ..Default::default()
    };
    for line in io::stdin().lines() {
        let file = line?;
        let mut wav = hound::WavReader::open(&file)?;
        let spec = wav.spec();
        ensure!(
            spec.sample_rate == 16000 && spec.bits_per_sample == 16 && spec.channels == 1,
            "expected 16 kHz mono PCM16"
        );
        let pcm = wav
            .samples::<i16>()
            .map(|x| x.map(|s| f32::from(s) / 32768.0))
            .collect::<Result<Vec<_>, _>>()?;
        let start = Instant::now();
        let mut stream = session.stream(&run, &StreamOptions::default())?;
        // Silero emits 30 ms frames. Replay without microphone pacing.
        for frame in pcm.chunks(480) {
            stream.feed(frame)?;
        }
        let stop = Instant::now();
        stream.finalize()?;
        let text = stream.text().full;
        let end = Instant::now();
        println!(
            "{}",
            json!({"file":file,"text":text,
            "finalize_ms":end.duration_since(stop).as_secs_f64()*1000.0,
            "compute_ms":end.duration_since(start).as_secs_f64()*1000.0})
        );
    }
    Ok(())
}
