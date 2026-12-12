use crate::dsp::RATE;
use anyhow::{Context, Result, ensure};
use rubato::{FftFixedInOut, Resampler};
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use symphonia::core::{
    audio::SampleBuffer, codecs::CODEC_TYPE_MP3, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, probe::Hint,
};

type Block = Result<Vec<f32>, String>;

pub struct Playback {
    pub id: u64,
    blocks: Receiver<Block>,
    current: std::vec::IntoIter<f32>,
}

impl Playback {
    pub fn start(id: u64, path: PathBuf) -> Self {
        // Dropping the receiver on stop/restart also cancels a blocked decoder.
        let (sender, blocks) = mpsc::sync_channel(8);
        std::thread::spawn(move || {
            if let Err(error) = decode(&path, &sender) {
                let _ = sender.send(Err(format!("Ошибка MP3: {error:#}")));
            }
        });
        Self {
            id,
            blocks,
            current: Vec::new().into_iter(),
        }
    }

    pub fn sample(&mut self) -> Result<Option<f32>, String> {
        if let Some(sample) = self.current.next() {
            return Ok(Some(sample));
        }
        match self.blocks.try_recv() {
            Ok(block) => {
                self.current = block?.into_iter();
                Ok(self.current.next())
            }
            Err(TryRecvError::Empty) => Ok(Some(0.0)),
            Err(TryRecvError::Disconnected) => Ok(None),
        }
    }
}

fn decode(path: &Path, sender: &SyncSender<Block>) -> Result<()> {
    let source = File::open(path).context("Не удалось открыть файл")?;
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut reader = symphonia::default::get_probe()
        .format(&hint, stream, &options, &Default::default())
        .context("Проверьте формат файла")?
        .format;
    let track = reader.default_track().context("Нет аудиодорожки")?;
    let track_id = track.id;
    let params = &track.codec_params;
    ensure!(params.codec == CODEC_TYPE_MP3, "Требуется MP3");
    let rate = params.sample_rate.context("Неизвестная частота")? as usize;
    let mut decoder = symphonia::default::get_codecs().make(params, &Default::default())?;
    let mut converter = FftFixedInOut::<f32>::new(rate, RATE, 512, 1)?;
    let size = converter.input_frames_next();
    let mut skip = converter.output_delay();
    let mut pending = Vec::with_capacity(size);
    let mut total = 0usize;
    let mut sent = 0usize;
    loop {
        let packet = match reader.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(err)) if err.kind() == ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = decoder.decode(&packet)?;
        let spec = *decoded.spec();
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks_exact(spec.channels.count()) {
            pending.push(frame.iter().sum::<f32>() / frame.len() as f32);
            total += 1;
            if pending.len() == size {
                let mut out = converter.process(&[&pending], None)?.remove(0);
                pending.clear();
                out.drain(..skip);
                skip = 0;
                sent += out.len();
                if sender.send(Ok(out)).is_err() {
                    return Ok(());
                }
            }
        }
    }
    ensure!(total > 0, "Файл пуст или повреждён");
    // Flush the FFT overlap and discard padding, including for very short clips.
    let length = total * RATE / rate;
    while sent < length {
        pending.resize(size, 0.0);
        let mut out = converter.process(&[&pending], None)?.remove(0);
        pending.clear();
        out.drain(..skip);
        skip = 0;
        out.truncate(length - sent);
        sent += out.len();
        if sender.send(Ok(out)).is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_reports_error_and_finishes() {
        let mut playback = Playback::start(5, PathBuf::new());
        assert_eq!(playback.id, 5);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            match playback.sample() {
                Err(message) => {
                    assert!(message.contains("открыть файл"));
                    break;
                }
                Ok(Some(0.0)) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                other => panic!("unexpected decoder response: {other:?}"),
            }
        }
    }
}
