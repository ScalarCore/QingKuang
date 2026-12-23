use windows::{
    core::Result,
    Win32::{
        Media::Audio::*,
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER},
    },
};

use std::{collections::VecDeque, ptr};

pub(super) struct Input {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    rate: u32,
    bytes: usize,
    float: bool,
    phase: u32,
    pending: VecDeque<i16>,
}

impl Input {
    // The recorder's encoder has already initialized COM on this thread.
    pub(super) fn start() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let render = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let client: IAudioClient = render.Activate(CLSCTX_ALL, None)?;
            let mix = client.GetMixFormat()?;
            let wave = ptr::read_unaligned(mix);
            // WAVEFORMATEXTENSIBLE starts with WAVEFORMATEX and puts the
            // sub-format GUID at byte 24. PCM and float differ in Data1.
            let mut tag = wave.wFormatTag;
            if tag == 0xfffe && wave.cbSize >= 22 {
                let subtype = ptr::read_unaligned(mix.cast::<u8>().add(24).cast::<u32>());
                tag = if subtype == 1 || subtype == 3 {
                    subtype as u16
                } else {
                    0
                };
            }
            let channels = usize::from(wave.nChannels);
            let rate = wave.nSamplesPerSec;
            let bytes = usize::from(wave.wBitsPerSample / 8);
            let float = tag == 3;
            let valid = (1..=32).contains(&channels)
                && (8000..=384000).contains(&rate)
                && usize::from(wave.nBlockAlign) == channels * bytes
                && ((float && wave.wBitsPerSample == 32)
                    || (tag == 1 && matches!(wave.wBitsPerSample, 16 | 24 | 32)));
            let initialized = if valid {
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    2_000_000,
                    0,
                    mix,
                    None,
                )
            } else {
                Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x80070057u32 as i32,
                )))
            };
            CoTaskMemFree(Some(mix.cast()));
            initialized?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(Self {
                client,
                capture,
                channels,
                rate,
                bytes,
                float,
                phase: 0,
                pending: VecDeque::new(),
            })
        }
    }

    pub(super) fn read(&mut self, samples: &mut [u8]) -> Result<()> {
        unsafe {
            // Limit accumulated audio to 200 ms so a slow encoder cannot build
            // an unbounded queue. Do not hold driver buffers across encoding.
            for _ in 0..64 {
                if self.capture.GetNextPacketSize()? == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = data.is_null() || (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
                let stride = self.bytes * self.channels;
                if frames <= self.rate {
                    for i in 0..frames as usize {
                        let value = if silent {
                            0
                        } else {
                            let frame = std::slice::from_raw_parts(data.add(i * stride), stride);
                            pcm_mono(frame, self.bytes, self.float)
                        };
                        self.phase += 48000;
                        while self.phase >= self.rate {
                            self.phase -= self.rate;
                            self.pending.push_back(value);
                            if self.pending.len() > 9600 {
                                self.pending.pop_front();
                            }
                        }
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        for slot in samples.chunks_exact_mut(2) {
            slot.copy_from_slice(&self.pending.pop_front().unwrap_or_default().to_le_bytes());
        }
        Ok(())
    }
}

fn pcm_mono(frame: &[u8], bytes: usize, float: bool) -> i16 {
    let sum: f64 = frame
        .chunks_exact(bytes)
        .map(|s| {
            let value = match (bytes, float) {
                (4, true) => f32::from_le_bytes(s.try_into().unwrap()) as f64,
                (4, false) => i32::from_le_bytes(s.try_into().unwrap()) as f64 / 2147483648.,
                (3, _) => i32::from_le_bytes([0, s[0], s[1], s[2]]) as f64 / 2147483648.,
                (2, _) => i16::from_le_bytes(s.try_into().unwrap()) as f64 / 32768.,
                _ => 0.,
            };
            if value.is_finite() {
                value.clamp(-1., 1.)
            } else {
                0.
            }
        })
        .sum();
    (sum * 32768. / (frame.len() / bytes) as f64).round() as i16
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_playback_formats_to_mono() {
        let pair = [0.5f32.to_le_bytes(), (-0.25f32).to_le_bytes()].concat();
        assert_eq!(pcm_mono(&pair, 4, true), 4096);
        let pair = [(-3000i16).to_le_bytes(), 5000i16.to_le_bytes()].concat();
        assert_eq!(pcm_mono(&pair, 2, false), 1000);
        assert_eq!(pcm_mono(&[0, 0, 0x80], 3, false), i16::MIN);
        assert_eq!(pcm_mono(&f32::NAN.to_le_bytes(), 4, true), 0);
    }
}
