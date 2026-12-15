use super::*;
use std::{
    env, fs,
    os::windows::ffi::OsStrExt,
    time::{SystemTime, UNIX_EPOCH},
};

#[test]
fn clipboard_payload_reverses_bgra_rows_and_makes_alpha_opaque() {
    for h in [1, 2, 3, 7] {
        let (pixel_count, bytes) = dimensions(3, h).unwrap();
        let mut output = vec![0u8; size_of::<BITMAPINFOHEADER>() + bytes];
        let pixels: Vec<_> = (0..pixel_count as u32).map(|p| p * 0x112233).collect();
        write_dib(&pixels, 3, h, &mut output);
        let hdr = unsafe { ptr::read_unaligned::<BITMAPINFOHEADER>(output.as_ptr().cast()) };
        assert_eq!(
            (hdr.biWidth, hdr.biHeight, hdr.biBitCount, hdr.biCompression),
            (3, h, 32, BI_RGB)
        );
        let result: Vec<_> = output[size_of::<BITMAPINFOHEADER>()..]
            .chunks_exact(4)
            .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
            .collect();
        assert_eq!(
            result,
            pixels
                .chunks_exact(3)
                .rev()
                .flatten()
                .map(|p| p | 0xff000000)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn filename_extension_has_priority_over_dialog_selection() {
    for path in ["x.JPG", "文件.JPEG", "test.jpeg"] {
        assert!(jpeg_extension(
            &path.encode_utf16().collect::<Vec<_>>(),
            false
        ));
    }
    for path in ["x.PnG", "文件.png"] {
        assert!(!jpeg_extension(
            &path.encode_utf16().collect::<Vec<_>>(),
            true
        ));
    }
    assert!(jpeg_extension(&[b'a' as u16], true));
    assert!(!jpeg_extension(&[], false));
}

#[test]
fn native_encoders_write_png_and_jpeg() {
    unsafe {
        let mut token = 0;
        let mut start: GdiplusStartupInput = zeroed();
        start.GdiplusVersion = 1;
        assert_eq!(GdiplusStartup(&mut token, &start, ptr::null_mut()), Ok);
        let pixels = [0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff];
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        for (jpeg, ext, magic) in [
            (false, "png", b"\x89PNG\r\n\x1a\n".as_slice()),
            (true, "jpg", b"\xff\xd8\xff".as_slice()),
        ] {
            let target = env::temp_dir().join(format!(
                "QingKuang-export-{}-{stamp}.{ext}",
                std::process::id()
            ));
            let path: Vec<_> = target.as_os_str().encode_wide().chain([0]).collect();
            assert!(encode(&path, pixels.as_ptr(), 2, 2, jpeg));
            let bytes = fs::read(&target).unwrap();
            fs::remove_file(&target).unwrap();
            assert!(bytes.starts_with(magic));
        }
        GdiplusShutdown(token);
    }
}
