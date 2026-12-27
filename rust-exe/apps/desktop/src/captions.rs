use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{path::Path, sync::mpsc::sync_channel, time::Duration};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Segment {
    samples: Vec<i16>,
    phase: u32,
    silence: usize,
}
impl Segment {
    fn push(&mut self, sample: f32, rate: u32) -> Option<Vec<i16>> {
        self.phase += 16000;
        if self.phase < rate {
            return None;
        }
        self.phase -= rate;
        if sample.abs() < 0.008 {
            if self.samples.is_empty() {
                return None;
            }
            self.silence += 1;
        } else {
            self.silence = 0
        }
        self.samples.push((sample * 32767.) as i16);
        if self.samples.len() >= 96000 || self.silence >= 8000 {
            let voiced = self.samples.len() - self.silence;
            self.silence = 0;
            let clip = std::mem::take(&mut self.samples);
            return (voiced > 3200).then_some(clip);
        }
        None
    }
}

pub fn capture(
    root: &Path,
    stop: CancellationToken,
    out: tokio::sync::mpsc::Sender<String>,
) -> Result<(), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("未找到系统播放设备")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    if config.sample_format() != cpal::SampleFormat::F32 || config.sample_rate().0 < 16000 {
        return Err("不支持当前播放设备格式".into());
    }
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let mut segment = Segment::default();
    let (tx, rx) = sync_channel(2);
    let errors = tx.clone();
    let stream = device
        .build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                for frame in data.chunks_exact(channels) {
                    if let Some(clip) =
                        segment.push(frame.iter().sum::<f32>() / channels as f32, rate)
                    {
                        let _ = tx.try_send(Ok(clip));
                    }
                }
            },
            move |e| {
                let _ = errors.try_send(Err(e.to_string()));
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let tmp = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let path = tmp.path().join("audio.wav");
    while !stop.is_cancelled() {
        let clip = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(v) => v?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return Err("播放设备已断开".into()),
        };
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).map_err(|e| e.to_string())?;
        for s in clip {
            writer.write_sample(s).map_err(|e| e.to_string())?;
        }
        writer.finalize().map_err(|e| e.to_string())?;
        let text = super::extensions::read_cancel("asr", &path, root, Some(&stop))?;
        if matches!(
            out.try_send(text),
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
        ) {
            break;
        }
    }
    Ok(())
}

#[test]
fn silence_and_continuous_speech() {
    let mut segment = Segment::default();
    for _ in 0..48000 {
        assert!(segment.push(0., 48000).is_none())
    }
    let mut clips = Vec::new();
    for i in 0..336000 {
        if let Some(v) = segment.push(if i < 312000 { 0.2 } else { 0. }, 48000) {
            clips.push(v.len())
        }
    }
    assert_eq!(clips, [96000, 16000]);
}
