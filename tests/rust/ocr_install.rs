use super::*;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

#[test]
fn streamed_verification_accepts_only_exact_lengths_and_hashes() {
    for size in [0, 5, 65536, 65539] {
        let bytes: Vec<_> = (0..size).map(|i| (i * 19) as u8).collect();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let mut actual = Vec::new();
        let last = std::cell::Cell::new(0);
        verified_copy(&bytes[..], &mut actual, size, &hash, |n| {
            assert!(n > last.get() && n <= size);
            last.set(n);
        })
        .unwrap();
        assert_eq!(actual, bytes);
        assert_eq!(last.get(), size);

        assert!(verified_copy(&bytes[..], io::sink(), size + 1, &hash, |_| {}).is_err());
        if size != 0 {
            assert!(verified_copy(&bytes[..], io::sink(), size - 1, &hash, |_| {}).is_err());
            let mut modified = bytes;
            modified[0] ^= 1;
            assert!(verified_copy(&modified[..], io::sink(), size, &hash, |_| {}).is_err());
        }
    }
}

#[test]
fn wheel_extraction_checks_the_named_member_and_does_not_extract_other_entries() {
    let dir = env::temp_dir();
    let (wheel, file) = Scratch::create(&dir).unwrap();
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let expected = b"test runtime";
    let hash = format!("{:x}", Sha256::digest(expected));
    let member = Member {
        name: "onnxruntime/capi/onnxruntime.dll",
        size: expected.len() as u64,
        hash: &hash,
    };
    zip.start_file("different.dll", options).unwrap();
    zip.write_all(b"decoy").unwrap();
    zip.start_file(member.name, options).unwrap();
    zip.write_all(expected).unwrap();
    drop(zip.finish().unwrap());
    let result = extract(wheel.path(), &dir, &member).unwrap();
    assert_eq!(fs::read(result.path()).unwrap(), expected);
    assert!(extract(
        wheel.path(),
        &dir,
        &Member {
            name: "missing.dll",
            ..member
        }
    )
    .is_err());
    assert!(extract(wheel.path(), &dir, &Member { size: 0, ..member }).is_err());
}

#[test]
fn uninstall_removes_only_the_model_files() {
    let root = std::env::temp_dir().join(format!("qk-ocr-uninstall-{}", std::process::id()));
    let ocr = root.join("ocr");
    fs::create_dir_all(&ocr).unwrap();
    for source in &SOURCES {
        fs::write(ocr.join(source.file), b"x").unwrap();
    }
    fs::write(ocr.join("notes.txt"), b"keep").unwrap();
    remove_models(&ocr).unwrap();
    assert!(SOURCES.iter().all(|s| !ocr.join(s.file).exists()));
    assert!(ocr.join("notes.txt").exists());
    fs::remove_file(ocr.join("notes.txt")).unwrap();
    remove_models(&ocr).unwrap();
    assert!(!ocr.exists());
    fs::remove_dir(root).unwrap();
}
