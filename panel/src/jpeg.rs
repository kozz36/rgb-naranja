//! Minimal binding to the system libturbojpeg (stable TurboJPEG 2 API).
use std::{
    ffi::{CStr, c_char, c_int, c_uchar, c_ulong, c_void},
    ptr, slice,
};

const TJPF_RGB: c_int = 0;
const TJPF_RGBA: c_int = 7;
const TJSAMP_420: c_int = 2;
const QUALITY: c_int = 85;

#[link(name = "turbojpeg")]
unsafe extern "C" {
    fn tjInitCompress() -> *mut c_void;
    fn tjInitDecompress() -> *mut c_void;
    fn tjDestroy(handle: *mut c_void) -> c_int;
    fn tjFree(buffer: *mut c_uchar);
    fn tjGetErrorStr2(handle: *mut c_void) -> *const c_char;
    #[rustfmt::skip]
    fn tjCompress2(handle: *mut c_void, src: *const c_uchar, width: c_int, pitch: c_int, height: c_int,
        format: c_int, jpeg: *mut *mut c_uchar, size: *mut c_ulong, subsampling: c_int, quality: c_int, flags: c_int) -> c_int;
    #[rustfmt::skip]
    fn tjDecompressHeader3(handle: *mut c_void, jpeg: *const c_uchar, size: c_ulong, width: *mut c_int,
        height: *mut c_int, subsampling: *mut c_int, colorspace: *mut c_int) -> c_int;
    #[rustfmt::skip]
    fn tjDecompress2(handle: *mut c_void, jpeg: *const c_uchar, size: c_ulong, dst: *mut c_uchar,
        width: c_int, pitch: c_int, height: c_int, format: c_int, flags: c_int) -> c_int;
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() { Err("TurboJPEG could not start".into()) } else { Ok(Self(raw)) }
    }
    fn error(&self) -> String {
        // SAFETY: the handle is live and the library returns a NUL-terminated string.
        unsafe { CStr::from_ptr(tjGetErrorStr2(self.0)) }.to_string_lossy().into_owned()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is non-null and owned here.
        unsafe { tjDestroy(self.0) };
    }
}

/// Reuses its output buffer: after the first frames it no longer allocates.
pub struct Encoder {
    handle: Handle,
    buffer: *mut c_uchar,
    capacity: c_ulong,
}

impl Encoder {
    pub fn new() -> Result<Self, String> {
        // SAFETY: plain constructor call.
        Ok(Self { handle: Handle::new(unsafe { tjInitCompress() })?, buffer: ptr::null_mut(), capacity: 0 })
    }

    pub fn encode(&mut self, rgba: &[u8], width: usize, height: usize) -> Result<&[u8], String> {
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            return Err("frame size does not match its dimensions".into());
        }
        let mut size = self.capacity;
        // SAFETY: `rgba` covers width*height*4 bytes; TurboJPEG owns and grows `buffer`.
        #[rustfmt::skip]
        let status = unsafe {
            tjCompress2(self.handle.0, rgba.as_ptr(), width as c_int, 0, height as c_int, TJPF_RGBA,
                &mut self.buffer, &mut size, TJSAMP_420, QUALITY, 0)
        };
        // The library may have reallocated the buffer to at least `size` bytes.
        self.capacity = self.capacity.max(size);
        if status != 0 {
            return Err(self.handle.error());
        }
        // SAFETY: on success `buffer` holds `size` initialised bytes.
        Ok(unsafe { slice::from_raw_parts(self.buffer, size as usize) })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: allocated by TurboJPEG, or null, which tjFree accepts.
        unsafe { tjFree(self.buffer) };
    }
}

/// Decodes to tightly packed RGB: (pixels, width, height).
pub fn decode(jpeg: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    // SAFETY: plain constructor call.
    let h = Handle::new(unsafe { tjInitDecompress() })?;
    let (mut w, mut t, mut s, mut c) = (0, 0, 0, 0);
    let len = jpeg.len() as c_ulong;
    // SAFETY: `jpeg` is valid for `len` bytes and the outputs are live locals.
    if unsafe { tjDecompressHeader3(h.0, jpeg.as_ptr(), len, &mut w, &mut t, &mut s, &mut c) } != 0 {
        return Err(h.error());
    }
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&t) {
        return Err(format!("unsupported picture size {w}x{t}"));
    }
    let mut rgb = vec![0; w as usize * t as usize * 3];
    // SAFETY: `rgb` has room for w*t RGB pixels with the default pitch.
    if unsafe { tjDecompress2(h.0, jpeg.as_ptr(), len, rgb.as_mut_ptr(), w, 0, t, TJPF_RGB, 0) } != 0 {
        return Err(h.error());
    }
    Ok((rgb, w as usize, t as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_frame_and_reuses_the_encoder() {
        let mut e = Encoder::new().unwrap();
        for value in [0u8, 200, 90] {
            let frame: Vec<u8> = [value, value, value, 255].repeat(64 * 32);
            let jpeg = e.encode(&frame, 64, 32).unwrap().to_vec();
            let (rgb, w, h) = decode(&jpeg).unwrap();
            assert_eq!((w, h), (64, 32));
            assert!(rgb.iter().all(|p| p.abs_diff(value) <= 2));
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Encoder::new().unwrap().encode(&[0; 8], 2, 2).is_err());
        assert!(decode(b"not a jpeg").is_err());
    }
}
