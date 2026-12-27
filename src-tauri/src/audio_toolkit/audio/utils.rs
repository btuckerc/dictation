use anyhow::Result;
use hound::{WavReader, WavSpec, WavWriter};
use log::debug;
use std::path::Path;

/// Read a WAV file and return normalised f32 samples.
pub fn read_wav_samples<P: AsRef<Path>>(file_path: P) -> Result<Vec<f32>> {
    let reader = WavReader::open(file_path.as_ref())?;
    let samples = reader
        .into_samples::<i16>()
        .map(|s| s.map(|v| v as f32 / i16::MAX as f32))
        .collect::<Result<Vec<f32>, _>>()?;
    Ok(samples)
}

/// Verify a WAV file by reading it back and checking the sample count.
pub fn verify_wav_file<P: AsRef<Path>>(file_path: P, expected_samples: usize) -> Result<()> {
    let reader = WavReader::open(file_path.as_ref())?;
    let actual_samples = reader.len() as usize;
    if actual_samples != expected_samples {
        anyhow::bail!(
            "WAV sample count mismatch: expected {}, got {}",
            expected_samples,
            actual_samples
        );
    }
    Ok(())
}

/// Save audio samples as a WAV file
pub fn save_wav_file<P: AsRef<Path>>(file_path: P, samples: &[f32]) -> Result<()> {
    let file = std::fs::File::create_new(file_path.as_ref())?;
    write_wav(std::io::BufWriter::new(file), samples)?;
    debug!("Saved WAV file: {:?}", file_path.as_ref());
    Ok(())
}

fn write_wav<W: std::io::Write + std::io::Seek>(sink: W, samples: &[f32]) -> Result<()> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = WavWriter::new(sink, spec)?;
    for chunk in samples.chunks(4096) {
        // Hound requires exactly the declared sample count, including the final short block.
        let mut block = writer.get_i16_writer(chunk.len() as u32);
        for sample in chunk {
            block.write_sample((sample * i16::MAX as f32) as i16);
        }
        block.flush()?;
    }

    writer.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_wav_matches_scalar_bytes_and_sample_count() {
        let dir = tempfile::tempdir().unwrap();
        let values = [
            -1.5,
            -1.0,
            -0.25,
            0.0,
            0.75,
            1.0,
            1.5,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        for len in [0, 1, 4095, 4096, 4097, 8195] {
            let samples: Vec<_> = values.into_iter().cycle().take(len).collect();
            let path = dir.path().join(format!("{len}.wav"));
            save_wav_file(&path, &samples).unwrap();
            verify_wav_file(&path, len).unwrap();
            assert!(verify_wav_file(&path, len + 1).is_err());

            let mut expected = std::io::Cursor::new(Vec::new());
            let spec = WavSpec {
                channels: 1,
                sample_rate: 16000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut scalar = WavWriter::new(&mut expected, spec).unwrap();
            for sample in samples {
                scalar
                    .write_sample((sample * i16::MAX as f32) as i16)
                    .unwrap();
            }
            scalar.finalize().unwrap();
            assert_eq!(std::fs::read(path).unwrap(), expected.into_inner());
        }
    }

    #[test]
    fn propagates_write_errors_in_full_and_partial_blocks() {
        // Leave one byte too little for the final sample in a fixed-size sink.
        for len in [4096, 4097] {
            let mut bytes = vec![0; 44 + len * 2 - 1];
            let sink = std::io::Cursor::new(bytes.as_mut_slice());
            let error = write_wav(sink, &vec![0.25; len]).unwrap_err();
            assert!(matches!(
                error.downcast_ref::<hound::Error>(),
                Some(hound::Error::IoError(e)) if e.kind() == std::io::ErrorKind::WriteZero
            ));
        }
    }

    #[test]
    fn propagates_buffered_errors_during_finalization() {
        // The header and sample fit in the buffer, but flushing before the header
        // rewrite fails because the underlying sink can only hold the header.
        let mut bytes = [0; 44];
        let sink = std::io::BufWriter::with_capacity(128, std::io::Cursor::new(&mut bytes[..]));
        assert!(write_wav(sink, &[0.25]).is_err());
    }

    #[test]
    fn saving_to_a_retained_path_cannot_overwrite_audio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.wav");
        save_wav_file(&path, &[0.25, -0.5]).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(save_wav_file(&path, &[0.75]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
