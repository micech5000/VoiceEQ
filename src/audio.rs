use crate::dsp::{Controls, Mixer, RATE};
use crate::mp3::Playback;
use anyhow::{Context, Result, ensure};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

#[derive(Default)]
pub struct Devices {
    pub mics: Vec<(String, String)>,
    pub cable: Option<String>,
    pub default_mic: Option<String>,
}

// Each call runs on a dedicated thread, separate from the window's COM apartment.
fn with_com<T>(job: impl FnOnce() -> Result<T>) -> Result<T> {
    wasapi::initialize_mta().ok()?;
    let result = job();
    // SAFETY: this balances the successful CoInitializeEx above, after all
    // COM interfaces created by job have been dropped on this same thread.
    unsafe { wasapi::deinitialize() };
    result
}

pub fn devices() -> Result<Devices> {
    thread::spawn(|| {
        with_com(|| {
            let enumerator = DeviceEnumerator::new()?;
            let mut devices = Devices {
                default_mic: enumerator
                    .get_default_device(Direction::Capture)
                    .and_then(|d| d.get_id())
                    .ok(),
                ..Default::default()
            };
            for direction in [Direction::Capture, Direction::Render] {
                let collection = enumerator.get_device_collection(direction)?;
                for index in 0..collection.get_nbr_devices()? {
                    let Ok(device) = collection.get_device_at_index(index) else {
                        continue;
                    };
                    let (Ok(name), Ok(id)) = (device.get_friendlyname(), device.get_id()) else {
                        continue;
                    };
                    let interface = device.get_interface_friendlyname().unwrap_or_default();
                    let label = format!("{name} {interface}").to_lowercase();
                    let is_cable = label.contains("vb-audio virtual cable")
                        || label.contains("vb-audio cable")
                        || label.contains("vb-cable");
                    match direction {
                        Direction::Capture if !is_cable && !label.contains("cable output") => {
                            devices.mics.push((id, name));
                        }
                        Direction::Render
                            if label.contains("cable input") && !label.contains("16ch") =>
                        {
                            devices.cable = Some(id);
                        }
                        Direction::Render
                            if is_cable && !label.contains("16ch") && devices.cable.is_none() =>
                        {
                            devices.cable = Some(id);
                        }
                        _ => {}
                    }
                }
            }
            Ok(devices)
        })
    })
    .join()
    .map_err(|_| anyhow::anyhow!("Ошибка поиска устройств"))?
}

pub enum Command {
    Update(Controls),
    Sound(Option<Playback>),
}

pub enum Event {
    Ready,
    Finished(u64, Option<String>),
    Failed(String),
}

pub struct Session {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    peak: Arc<AtomicU32>,
}

impl Session {
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Ordering::Relaxed))
    }
}

pub fn start(mic: String, cable: String, controls: Controls) -> Session {
    let (commands, requests) = mpsc::channel();
    let (notify, events) = mpsc::channel();
    let peak = Arc::new(AtomicU32::new(0));
    let meter = peak.clone();
    thread::spawn(move || {
        let result = with_com(|| stream(&mic, &cable, controls, requests, &notify, &meter));
        if let Err(error) = result {
            let _ = notify.send(Event::Failed(format!("{error:#}")));
        }
    });
    Session {
        commands,
        events,
        peak,
    }
}

fn stream(
    mic: &str,
    cable: &str,
    controls: Controls,
    requests: Receiver<Command>,
    notify: &Sender<Event>,
    meter: &AtomicU32,
) -> Result<()> {
    let devices = DeviceEnumerator::new()?;
    let mut input = devices.get_device(mic)?.get_iaudioclient()?;
    let mut output = devices.get_device(cable)?.get_iaudioclient()?;
    // SPEAKER_FRONT_CENTER is the standard mono channel mask.
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 1, Some(0x4));
    let stereo = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
    let capture_mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: 600_000,
    };
    input
        .initialize_client(&format, Direction::Capture, capture_mode, None)
        .context("Проверьте доступ к микрофону в Windows")?;
    let render_mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: output.get_device_period()?.0,
    };
    output
        .initialize_client(&stereo, Direction::Render, render_mode, None)
        .context("Не удалось подключить CABLE Input")?;
    let ready = output.set_get_eventhandle()?;
    let capture = input.get_audiocaptureclient()?;
    let render = output.get_audiorenderclient()?;
    let mut packet = vec![0.0f32; input.get_buffer_size()? as usize];
    let mut buffer = vec![0.0f32; 2 * output.get_buffer_size()? as usize];
    let mut queue = VecDeque::with_capacity(packet.len() + RATE / 10);
    queue.resize(RATE / 100, 0.0);
    let mut mixer = Mixer::new(controls);
    let mut playing: Option<Playback> = None;
    input.start_stream().context("Микрофон недоступен")?;
    output.start_stream().context("VB-CABLE недоступен")?;
    notify.send(Event::Ready)?;
    let mut last_packet = std::time::Instant::now();
    loop {
        ready.wait_for_event(1000).context("VB-CABLE не отвечает")?;
        loop {
            match requests.try_recv() {
                Ok(Command::Update(settings)) => mixer.set(settings),
                Ok(Command::Sound(sound)) => playing = sound,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    input.stop_stream()?;
                    output.stop_stream()?;
                    return Ok(());
                }
            }
        }
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (count, _) = capture.read_from_device(bytemuck::cast_slice_mut(&mut packet))?;
            if count == 0 {
                break;
            }
            queue.extend(&packet[..count as usize]);
            last_packet = std::time::Instant::now();
        }
        ensure!(
            last_packet.elapsed().as_secs() < 2,
            "Микрофон перестал отвечать"
        );
        let frames = output.get_available_space_in_frames()? as usize;
        if frames == 0 {
            continue;
        }
        // Independent device clocks drift. Keep only the most recent 40 ms
        // beyond this block so that latency stays bounded even after a stall.
        let stale = queue.len().saturating_sub(frames + RATE / 25);
        queue.drain(..stale);
        let mut peak = 0.0f32;
        let block = &mut buffer[..frames * 2];
        for pair in block.as_chunks_mut::<2>().0 {
            let mut sound = 0.0;
            if let Some(track) = &mut playing {
                match track.sample() {
                    Ok(Some(value)) => sound = value,
                    ended => {
                        notify.send(Event::Finished(track.id, ended.err()))?;
                        playing = None;
                    }
                }
            }
            let sample = mixer.mix(queue.pop_front().unwrap_or_default(), sound);
            peak = peak.max(sample.abs());
            pair.fill(sample);
        }
        render.write_to_device(bytemuck::cast_slice(block), None)?;
        // Positive IEEE floats sort like their bit patterns. A minimized UI
        // consumes no queue space and still sees the loudest intervening peak.
        meter.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}
