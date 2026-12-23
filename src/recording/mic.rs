//! Default input device. The recorder thread owns all WinMM buffers.
use super::tr;
use std::{
    collections::VecDeque,
    mem::{size_of, zeroed},
    ptr,
};
use windows_sys::Win32::Media::Audio::*;
const HEADER: u32 = size_of::<WAVEHDR>() as u32;
const COUNT: usize = 32;
const CHUNK: usize = 3840; // 40 ms, 48 kHz mono signed PCM16
struct Slot {
    header: WAVEHDR,
    data: [u8; CHUNK],
}
pub(super) struct Input {
    device: HWAVEIN,
    slots: Vec<*mut Slot>,
    cursor: usize,
    pending: VecDeque<u8>,
}
fn check(code: u32) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!(
            "{} ({code})",
            tr(
                "麦克风不可用，请检查默认输入设备及权限。",
                "Check the default microphone and permissions."
            )
        ))
    }
}
impl Input {
    pub(super) fn start() -> Result<Self, String> {
        unsafe {
            let fmt = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 96000,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut device = ptr::null_mut();
            check(waveInOpen(&mut device, WAVE_MAPPER, &fmt, 0, 0, 0))?;
            let mut input = Self {
                device,
                slots: Vec::with_capacity(COUNT),
                cursor: 0,
                pending: VecDeque::new(),
            };
            for _ in 0..COUNT {
                let slot = Box::into_raw(Box::new(zeroed::<Slot>()));
                let h = ptr::addr_of_mut!((*slot).header);
                (*h).lpData = ptr::addr_of_mut!((*slot).data).cast();
                (*h).dwBufferLength = CHUNK as u32;
                let code = waveInPrepareHeader(device, h, HEADER);
                if code != 0 {
                    drop(Box::from_raw(slot));
                    check(code)?;
                }
                input.slots.push(slot);
                check(waveInAddBuffer(device, h, HEADER))?;
            }
            check(waveInStart(device))?;
            Ok(input)
        }
    }
    pub(super) fn read(&mut self, samples: &mut [u8]) -> Result<(), String> {
        unsafe {
            for _ in 0..COUNT {
                let slot = self.slots[self.cursor];
                let h = ptr::addr_of_mut!((*slot).header);
                // WAVEHDR is packed; only the low flag byte is needed.
                let flags = ptr::read_volatile(ptr::addr_of!((*h).dwFlags).cast::<u8>());
                if flags & WHDR_DONE as u8 == 0 {
                    break;
                }
                let n = ((*h).dwBytesRecorded as usize).min(CHUNK) & !1;
                if n > 0 {
                    self.pending.extend(&(&(*slot).data)[..n]);
                    let extra = self.pending.len().saturating_sub(19200);
                    self.pending.drain(..extra);
                }
                check(waveInAddBuffer(self.device, h, HEADER))?;
                self.cursor = (self.cursor + 1) % COUNT;
            }
        }
        for slot in samples.chunks_exact_mut(2) {
            slot[0] = self.pending.pop_front().unwrap_or_default();
            slot[1] = self.pending.pop_front().unwrap_or_default();
        }
        Ok(())
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.device);
            for slot in self.slots.drain(..) {
                if waveInUnprepareHeader(self.device, ptr::addr_of_mut!((*slot).header), HEADER)
                    == 0
                {
                    drop(Box::from_raw(slot));
                }
            }
            waveInClose(self.device);
        }
    }
}
