//! Sound track of a playing video: `ffmpeg` decodes it to 32-bit float PCM at the default output device's
//! rate and channel count, and a cpal stream plays it. Harness plays the sound itself, so it needs no
//! `ffplay` and follows Harness's own output device.

use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use super::probe;

/// Decoded sound kept ahead of the device, in seconds.
const AHEAD_SECS: usize = 1;

type Queue = Arc<Mutex<VecDeque<f32>>>;

/// Plays the sound of `path` from `pos` seconds until `stop` is set or the track ends. Runs on its own
/// thread (the cpal stream must stay on the thread that made it).
pub(super) fn start(path: &Path, pos: f64, stop: Arc<AtomicBool>) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        // 修复：以前用 ffplay 播放声音，没装 ffplay 或被系统路由到别的输出设备时视频没有声音且无提示。
        let _ = play(&path, pos, &stop);
    });
}

fn play(path: &Path, pos: f64, stop: &AtomicBool) -> Result<(), String> {
    let ffmpeg = probe::tool("ffmpeg").ok_or("ffmpeg is not installed")?;
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no sound output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let (rate, channels) = (config.sample_rate, config.channels);
    let mut child = probe::command(ffmpeg)
        .args(["-v", "error", "-ss", &format!("{pos:.3}"), "-i"])
        .arg(path)
        .args(["-vn", "-sn", "-f", "f32le"])
        .args([
            "-ac",
            &channels.to_string(),
            "-ar",
            &rate.to_string(),
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().ok_or("ffmpeg has no output")?;
    let queue: Queue = Arc::new(Mutex::new(VecDeque::new()));
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &config, queue.clone()),
        SampleFormat::I16 => build::<i16>(&device, &config, queue.clone()),
        SampleFormat::U16 => build::<u16>(&device, &config, queue.clone()),
        SampleFormat::I32 => build::<i32>(&device, &config, queue.clone()),
        other => Err(format!("unsupported sample format {other}")),
    };
    let result = stream.and_then(|stream| {
        stream.play().map_err(|e| e.to_string())?;
        let cap = rate as usize * usize::from(channels) * AHEAD_SECS;
        feed(stdout, &queue, cap, stop);
        Ok(())
    });
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &StreamConfig,
    queue: Queue,
) -> Result<Stream, String> {
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let mut queue = queue.lock().ok();
                for sample in data.iter_mut() {
                    let value = queue.as_mut().and_then(|q| q.pop_front()).unwrap_or(0.0);
                    *sample = T::from_sample(value);
                }
            },
            |_| {},
            None,
        )
        .map_err(|e| e.to_string())
}

fn queued(queue: &Queue) -> usize {
    queue.lock().map_or(0, |q| q.len())
}

/// Moves decoded samples into the queue, keeping at most `cap` ahead; then lets the tail play out.
fn feed(mut stdout: impl Read, queue: &Queue, cap: usize, stop: &AtomicBool) {
    let mut buf = vec![0u8; 16 * 1024];
    let mut carry: Vec<u8> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        if queued(queue) >= cap {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        carry.extend_from_slice(buf.get(..n).unwrap_or_default());
        let whole = carry.len() / 4 * 4;
        if let Ok(mut q) = queue.lock() {
            q.extend(
                carry
                    .get(..whole)
                    .unwrap_or_default()
                    .chunks_exact(4)
                    .map(|b| <[u8; 4]>::try_from(b).map_or(0.0, f32::from_le_bytes)),
            );
        }
        carry.drain(..whole);
    }
    while !stop.load(Ordering::SeqCst) && queued(queue) > 0 {
        std::thread::sleep(Duration::from_millis(20));
    }
}
