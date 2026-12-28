//! PM64 bulk protocol of the panel (USB 87ad:70db).
//!
//! Handshake: 64-byte request, reply of up to 1024 bytes with the model (PM) at byte 24 and the
//! variant (SUB) at byte 36. Frame: 64-byte header plus JPEG, in 16 KiB writes, closed by an
//! empty packet when the total is a multiple of the 512-byte USB packet.
use crate::{HEIGHT, WIDTH};
use rusb::{Context, DeviceHandle, UsbContext};
use std::time::Duration;

const VENDOR: u16 = 0x87ad;
const PRODUCT: u16 = 0x70db;
const OUT: u8 = 0x01;
const IN: u8 = 0x81;
const MAGIC: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
const MODEL: u8 = 64;
const CHUNK: usize = 16 * 1024;

/// The two transfers the protocol needs, so tests can run without hardware.
pub trait Link {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, String>;
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, String>;
}

pub struct UsbLink(DeviceHandle<Context>);

impl UsbLink {
    pub fn open() -> Result<Self, String> {
        let say = |what: &str, e: rusb::Error| format!("USB panel: {what}: {e}");
        let context = Context::new().map_err(|e| say("cannot start libusb", e))?;
        let device = context
            .devices()
            .map_err(|e| say("cannot list devices", e))?
            .iter()
            .find(|d| {
                d.device_descriptor().is_ok_and(|x| (x.vendor_id(), x.product_id()) == (VENDOR, PRODUCT))
            })
            .ok_or("USB panel: 87ad:70db is not connected")?;
        let handle = device.open().map_err(|e| say("cannot open", e))?;
        // The interface is vendor specific, so there is no kernel driver to detach.
        handle.claim_interface(0).map_err(|e| say("cannot claim (is another program using it?)", e))?;
        Ok(Self(handle)) // dropping the handle releases the interface
    }
}

impl Link for UsbLink {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, String> {
        self.0.write_bulk(OUT, bytes, Duration::from_secs(5)).map_err(|e| format!("USB panel: write: {e}"))
    }
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, String> {
        self.0.read_bulk(IN, bytes, Duration::from_secs(1)).map_err(|e| format!("USB panel: read: {e}"))
    }
}

pub struct Panel<L: Link> {
    link: L,
    /// The variant byte of the handshake.
    pub variant: u8,
    message: Vec<u8>,
}

impl<L: Link> Panel<L> {
    /// Refuses any model other than the known 1600x720 one before sending pictures.
    pub fn connect(mut link: L) -> Result<Self, String> {
        let mut request = [0; 64];
        request[..4].copy_from_slice(&MAGIC);
        request[56] = 1;
        if link.write(&request)? != request.len() {
            return Err("USB panel: incomplete handshake request".into());
        }
        let mut reply = [0; 1024];
        let length = link.read(&mut reply)?;
        if length < 41 {
            return Err(format!("USB panel: handshake reply of only {length} bytes"));
        }
        if reply[24] != MODEL {
            return Err(format!("USB panel: expected model {MODEL}, found {}", reply[24]));
        }
        Ok(Self { link, variant: reply[36], message: Vec::new() })
    }

    /// Every variant but 3 is mounted upside down and expects frames turned by 180 degrees.
    pub fn upside_down(&self) -> bool {
        self.variant != 3
    }

    pub fn send(&mut self, jpeg: &[u8]) -> Result<(), String> {
        let mut header = [0; 64];
        header[..4].copy_from_slice(&MAGIC);
        for (at, value) in [(4, 2), (8, WIDTH), (12, HEIGHT), (56, 2), (60, jpeg.len())] {
            header[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
        }
        self.message.clear();
        self.message.extend_from_slice(&header);
        self.message.extend_from_slice(jpeg);
        for chunk in self.message.chunks(CHUNK) {
            if self.link.write(chunk)? != chunk.len() {
                return Err("USB panel: incomplete write".into());
            }
        }
        if self.message.len().is_multiple_of(512) {
            self.link.write(&[])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        reply: Vec<u8>,
        writes: Vec<Vec<u8>>,
        short: bool,
    }

    impl Link for Fake {
        fn write(&mut self, bytes: &[u8]) -> Result<usize, String> {
            self.writes.push(bytes.to_vec());
            Ok(bytes.len() - usize::from(self.short && bytes.len() > 64))
        }
        fn read(&mut self, bytes: &mut [u8]) -> Result<usize, String> {
            bytes[..self.reply.len()].copy_from_slice(&self.reply);
            Ok(self.reply.len())
        }
    }

    fn fake(length: usize, model: u8, variant: u8) -> Fake {
        let mut reply = vec![0; length];
        for (at, value) in [(24, model), (36, variant)] {
            if at < length {
                reply[at] = value;
            }
        }
        Fake { reply, writes: vec![], short: false }
    }

    #[test]
    fn handshake_reads_the_variant_and_refuses_other_models() {
        let p = Panel::connect(fake(1024, 64, 2)).unwrap();
        assert!(p.upside_down());
        assert_eq!(p.link.writes.len(), 1);
        let mut expected = [0; 64];
        expected[..4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        expected[56] = 1;
        assert_eq!(p.link.writes[0], expected);
        assert!(!Panel::connect(fake(41, 64, 3)).unwrap().upside_down());
        assert!(Panel::connect(fake(1024, 65, 0)).is_err());
        assert!(Panel::connect(fake(40, 64, 0)).is_err());
    }

    #[test]
    fn frames_carry_the_header_in_bounded_writes() {
        let mut p = Panel::connect(fake(1024, 64, 0)).unwrap();
        let jpeg: Vec<u8> = (0..40_000u32).map(|i| i as u8).collect();
        p.send(&jpeg).unwrap();
        let writes = &p.link.writes[1..];
        assert_eq!(writes.iter().map(Vec::len).collect::<Vec<_>>(), [16384, 16384, 7296]);
        let all = writes.concat();
        let word = |at: usize| u32::from_le_bytes(all[at..at + 4].try_into().unwrap());
        assert_eq!(all[..4], [0x12, 0x34, 0x56, 0x78]);
        assert_eq!([4, 8, 12, 56, 60].map(word), [2, 1600, 720, 2, 40_000]);
        assert_eq!(all[64..], jpeg);
    }

    #[test]
    fn an_empty_packet_closes_only_aligned_frames() {
        let mut p = Panel::connect(fake(1024, 64, 0)).unwrap();
        p.send(&[1; 512 * 3 - 64]).unwrap();
        assert_eq!(p.link.writes[1..].iter().map(Vec::len).collect::<Vec<_>>(), [1536, 0]);
    }

    #[test]
    fn a_short_write_is_an_error() {
        let mut p = Panel::connect(fake(1024, 64, 0)).unwrap();
        p.link.short = true;
        assert!(p.send(&[1; 5000]).is_err());
    }
}
