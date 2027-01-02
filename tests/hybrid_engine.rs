#![forbid(unsafe_code)]

use flate2::{Compression, write::GzEncoder};
use mithrilzip::archive::{
    BackendKind, CreateOptions, CreateSettings, Engine, FORMATS, PROGRESS_UNKNOWN, ReadOnlyReason,
    archive_write_capabilities, temporary,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn discover_7z_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MITHRILZIP_7ZIP").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let names = if cfg!(windows) {
        ["7z.exe", "7zz.exe"]
    } else {
        ["7zz", "7z"]
    };
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let local_engine = home.join(".local/lib/mithrilzip/engine");
        for name in names {
            let cand = local_engine.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in names {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn collect_tree_hashes(root: &Path) -> BTreeMap<String, (u64, u32, Vec<u8>)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path).unwrap();
                let crc = crc32fast::hash(&bytes);
                out.insert(rel, (bytes.len() as u64, crc, bytes));
            }
        }
    }
    out
}

fn build_rich_zip(path: &Path) {
    let file = File::create(path).unwrap();
    let mut zw = ZipWriter::new(file);
    zw.set_comment("MithrilZip 0.9.0 Hybrid Engine Comment")
        .unwrap();

    let store = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let zstd_opt = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Zstd)
        .unix_permissions(0o755);

    zw.start_file("readme.txt", store).unwrap();
    zw.write_all(b"Hello from Stored ZIP entry!\n").unwrap();

    zw.start_file("empty.dat", store).unwrap();

    zw.start_file("pasta ação/sub nível/dados café.json", deflate)
        .unwrap();
    let json = r#"{"engine":"hybrid","items":[1,2,3,4,5],"text":"olá mundo"}"#.repeat(40);
    zw.write_all(json.as_bytes()).unwrap();

    zw.start_file("bin/script.sh", zstd_opt).unwrap();
    zw.write_all(b"#!/bin/sh\necho hybrid-zstd\n").unwrap();

    zw.finish().unwrap();
}

fn build_tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for &(name, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(1_700_000_000);
        header.set_cksum();
        builder.append_data(&mut header, name, data).unwrap();
    }
    builder.into_inner().unwrap()
}

/// Crafts a raw ZIP archive containing arbitrary (potentially malicious) entry filenames,
/// bypassing the `zip` crate's path sanitizer so we can test adversarial Zip Slip & symlinks.
fn write_raw_zip_entries(path: &Path, entries: &[(&str, &[u8], u32)]) {
    let mut buf: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();

    for &(name, data, external_attrs) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32fast::hash(data);
        let size = data.len() as u32;
        let local_offset = buf.len() as u32;

        // Local file header
        buf.extend_from_slice(b"PK\x03\x04");
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0u16.to_le_bytes()); // flags
        buf.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&size.to_le_bytes());
        buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&((3u16 << 8) | 20u16).to_le_bytes()); // Unix + v2.0
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x5421u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&external_attrs.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = buf.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    buf.extend_from_slice(&central);

    // End of central directory
    buf.extend_from_slice(b"PK\x05\x06");
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());

    fs::write(path, buf).unwrap();
}

/// Crafts a raw 512-byte USTAR TAR archive containing raw unvalidated paths or link targets.
fn write_raw_tar_entries(path: &Path, items: &[(&str, u8, &str, &[u8])]) {
    let mut out: Vec<u8> = Vec::new();
    for &(name, typeflag, linkname, data) in items {
        let mut hdr = [0u8; 512];
        let nb = name.as_bytes();
        hdr[..nb.len().min(100)].copy_from_slice(&nb[..nb.len().min(100)]);
        hdr[100..108].copy_from_slice(b"0000644\0");
        hdr[108..116].copy_from_slice(b"0000000\0");
        hdr[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(size_oct.as_bytes());
        hdr[136..148].copy_from_slice(b"14524702000\0");
        hdr[148..156].copy_from_slice(b"        ");
        hdr[156] = typeflag;
        let lb = linkname.as_bytes();
        hdr[157..157 + lb.len().min(100)].copy_from_slice(&lb[..lb.len().min(100)]);
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        let sum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
        let sum_oct = format!("{sum:06o}\0 ");
        hdr[148..156].copy_from_slice(sum_oct.as_bytes());
        out.extend_from_slice(&hdr);

        out.extend_from_slice(data);
        let pad = (512 - (data.len() % 512)) % 512;
        out.resize(out.len() + pad, 0);
    }
    out.resize(out.len() + 1024, 0);
    fs::write(path, out).unwrap();
}

#[test]
fn parity_native_zip_matches_sevenzip_byte_for_byte_and_metadata() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let Some(seven_z) = discover_7z_path() else {
        return;
    };
    let work = temporary(None).unwrap();
    let zip_path = work.path().join("parity.zip");
    build_rich_zip(&zip_path);
    let stop = AtomicBool::new(false);

    let archive = engine.open(&zip_path, None, &stop).unwrap();
    assert_eq!(archive.backend, BackendKind::NativeZip);
    assert_eq!(archive.format, "zip");
    assert_eq!(
        archive.comment.as_deref(),
        Some("MithrilZip 0.9.0 Hybrid Engine Comment")
    );
    assert_eq!(archive.file_count, 4);
    assert!(archive.editable);

    // Extract with NativeZipBackend
    let native_out = work.path().join("native_out");
    fs::create_dir_all(&native_out).unwrap();
    let progress = Arc::new(AtomicU8::new(0));
    let engine_prog = engine.clone().with_extract_progress(Arc::clone(&progress));
    engine_prog
        .extract(&archive, &native_out, None, None, &stop)
        .unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 100);

    // Extract with 7zz directly for byte-for-byte parity
    let seven_out = work.path().join("seven_out");
    fs::create_dir_all(&seven_out).unwrap();
    let status = Command::new(&seven_z)
        .args(["x", "-y", &format!("-o{}", seven_out.display()), "--"])
        .arg(&zip_path)
        .status()
        .unwrap();
    assert!(status.success(), "7zz extraction failed");

    let native_tree = collect_tree_hashes(&native_out);
    let seven_tree = collect_tree_hashes(&seven_out);
    assert_eq!(native_tree, seven_tree);

    // Verify CRC column matches actual extracted CRC-32 for every file entry.
    for entry in archive.entries.iter().filter(|e| !e.directory) {
        let (_, crc, _) = native_tree.get(&entry.path).unwrap();
        assert_eq!(entry.crc, format!("{crc:08X}"));
    }

    // Native integrity test passes cleanly.
    engine.test(&archive, None, &stop).unwrap();

    // Native zero-spawn preview returns exact content.
    let readme_id = archive
        .entries
        .iter()
        .position(|e| e.path == "readme.txt")
        .unwrap();
    let preview = engine
        .read_entry_bytes(&archive, readme_id, None, 1024, &stop)
        .unwrap();
    assert!(!preview.truncated);
    assert_eq!(preview.data, b"Hello from Stored ZIP entry!\n");
}

#[test]
fn parity_native_tar_gz_zst_and_standalone_zst() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let files: Vec<(&str, Vec<u8>)> = vec![
        (
            "docs/readme.txt",
            b"Native TAR single-pass streaming!\n".to_vec(),
        ),
        (
            "nested/a/b/c/unicode_café.txt",
            "Conteúdo UTF-8 com acentos áéíóú\n".repeat(30).into_bytes(),
        ),
        ("empty.txt", Vec::new()),
    ];
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let tar_bytes = build_tar_bytes(&refs);

    // 1. Plain .tar (editable via 7zz, read/extract via NativeTar)
    let tar_path = work.path().join("sample.tar");
    fs::write(&tar_path, &tar_bytes).unwrap();
    assert!(archive_write_capabilities(&tar_path).editable);

    // 2. .tar.gz (read-only)
    let tgz_path = work.path().join("sample.tar.gz");
    {
        let mut enc = GzEncoder::new(File::create(&tgz_path).unwrap(), Compression::fast());
        enc.write_all(&tar_bytes).unwrap();
        enc.finish().unwrap();
    }
    assert_eq!(
        archive_write_capabilities(&tgz_path).reason,
        Some(ReadOnlyReason::CompressedTar)
    );

    // 3. .tar.zst (read-only)
    let tzst_path = work.path().join("sample.tar.zst");
    {
        let mut enc =
            zstd::stream::write::Encoder::new(File::create(&tzst_path).unwrap(), 3).unwrap();
        enc.write_all(&tar_bytes).unwrap();
        enc.finish().unwrap();
    }
    assert_eq!(
        archive_write_capabilities(&tzst_path).reason,
        Some(ReadOnlyReason::CompressedTar)
    );

    let expected: BTreeMap<String, (u64, u32, Vec<u8>)> = files
        .iter()
        .map(|(k, v)| {
            (
                (*k).to_owned(),
                (v.len() as u64, crc32fast::hash(v), v.clone()),
            )
        })
        .collect();

    for (label, path, expected_editable) in [
        ("tar", &tar_path, true),
        ("tar.gz", &tgz_path, false),
        ("tar.zst", &tzst_path, false),
    ] {
        let archive = engine.open(path, None, &stop).unwrap();
        assert_eq!(
            archive.backend,
            BackendKind::NativeTar,
            "{label} should use NativeTar"
        );
        assert_eq!(
            archive.editable, expected_editable,
            "{label} editable mismatch"
        );
        assert_eq!(archive.file_count, 3, "{label} file_count mismatch");

        let out = work.path().join(format!("out_{label}"));
        fs::create_dir_all(&out).unwrap();
        engine.extract(&archive, &out, None, None, &stop).unwrap();
        assert_eq!(
            collect_tree_hashes(&out),
            expected,
            "{label} byte parity failed"
        );

        engine.test(&archive, None, &stop).unwrap();

        let id = archive
            .entries
            .iter()
            .position(|e| e.path == "docs/readme.txt")
            .unwrap();
        let preview = engine
            .read_entry_bytes(&archive, id, None, 16, &stop)
            .unwrap();
        assert!(preview.truncated);
        assert_eq!(preview.data, b"Native TAR singl");
    }

    // 4. Standalone .zst single-file stream
    let zst_payload = b"Standalone Zstandard payload bytes 1234567890!".repeat(100);
    let zst_path = work.path().join("report.log.zst");
    {
        let mut enc =
            zstd::stream::write::Encoder::new(File::create(&zst_path).unwrap(), 3).unwrap();
        enc.write_all(&zst_payload).unwrap();
        enc.finish().unwrap();
    }
    let zst_arc = engine.open(&zst_path, None, &stop).unwrap();
    assert_eq!(zst_arc.backend, BackendKind::NativeTar);
    assert!(!zst_arc.editable);
    assert_eq!(zst_arc.file_count, 1);
    assert_eq!(zst_arc.entries[0].path, "report.log");
    let zst_out = work.path().join("out_zst");
    fs::create_dir_all(&zst_out).unwrap();
    engine
        .extract(&zst_arc, &zst_out, None, None, &stop)
        .unwrap();
    assert_eq!(fs::read(zst_out.join("report.log")).unwrap(), zst_payload);
    engine.test(&zst_arc, None, &stop).unwrap();
}

#[test]
fn invisible_fallback_handles_encrypted_zip_and_lzma_zip_and_multivolume_7z() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let Some(seven_z) = discover_7z_path() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // 1. Encrypted ZIP -> falls back silently to 7-Zip and preserves password workflow.
    let secret_src = work.path().join("secret.txt");
    fs::write(&secret_src, b"top secret hybrid payload").unwrap();
    let enc_zip = work.path().join("encrypted.zip");
    engine
        .create(
            &enc_zip,
            std::slice::from_ref(&secret_src),
            CreateOptions {
                format: FORMATS[0],
                level: 1,
                password: Some("mithril-pass"),
                headers: false,
            },
            &stop,
        )
        .unwrap();

    let opened_enc = engine.open(&enc_zip, None, &stop).unwrap();
    assert_eq!(opened_enc.backend, BackendKind::SevenZip);
    assert!(opened_enc.encrypted);

    let bad_out = work.path().join("enc_bad");
    fs::create_dir_all(&bad_out).unwrap();
    let err = engine
        .extract(&opened_enc, &bad_out, None, Some("wrong-pass"), &stop)
        .unwrap_err();
    assert!(err.needs_password);

    let ok_out = work.path().join("enc_ok");
    fs::create_dir_all(&ok_out).unwrap();
    engine
        .extract(&opened_enc, &ok_out, None, Some("mithril-pass"), &stop)
        .unwrap();
    assert_eq!(
        fs::read(ok_out.join("secret.txt")).unwrap(),
        b"top secret hybrid payload"
    );

    // 2. LZMA-compressed ZIP created via `7zz a -tzip -mm=LZMA` -> transparent fallback!
    let lzma_src = work.path().join("lzma_data.txt");
    let lzma_payload = "LZMA inside ZIP fallback proof! ".repeat(500);
    fs::write(&lzma_src, lzma_payload.as_bytes()).unwrap();
    let lzma_zip = work.path().join("lzma_inside.zip");
    let status = Command::new(&seven_z)
        .args(["a", "-tzip", "-mm=LZMA", "-y", "--"])
        .arg(&lzma_zip)
        .arg(&lzma_src)
        .status()
        .unwrap();
    assert!(status.success(), "7zz LZMA zip creation failed");

    let opened_lzma = engine.open(&lzma_zip, None, &stop).unwrap();
    assert_eq!(opened_lzma.backend, BackendKind::SevenZip);
    let lzma_out = work.path().join("lzma_out");
    fs::create_dir_all(&lzma_out).unwrap();
    engine
        .extract(&opened_lzma, &lzma_out, None, None, &stop)
        .unwrap();
    assert_eq!(
        fs::read(lzma_out.join("lzma_data.txt")).unwrap(),
        lzma_payload.as_bytes()
    );

    // 3. Multi-volume `.7z.001` + `.7z.002` opened from `.7z.002` redirects cleanly via 7-Zip.
    let big_src = work.path().join("split_payload.bin");
    let mut pseudo = vec![0u8; 96 * 1024];
    for (i, b) in pseudo.iter_mut().enumerate() {
        *b = ((i.wrapping_mul(37)) ^ (i >> 3)) as u8;
    }
    fs::write(&big_src, &pseudo).unwrap();
    let vol_target = work.path().join("multi.7z");
    let first_vol = engine
        .create_with_settings(
            &vol_target,
            std::slice::from_ref(&big_src),
            CreateOptions {
                format: FORMATS[1],
                level: 0,
                password: None,
                headers: false,
            },
            CreateSettings {
                verify: false,
                solid: None,
                volume_bytes: Some(32 * 1024),
            },
            &stop,
        )
        .unwrap();
    let vol2 = first_vol.with_extension("002");
    assert!(vol2.is_file());
    let opened_vol = engine.open(&vol2, None, &stop).unwrap();
    assert_eq!(opened_vol.backend, BackendKind::SevenZip);
    assert_eq!(opened_vol.redirected_from.as_deref(), Some(vol2.as_path()));
}

#[test]
fn live_percentage_progress_updates_on_open_test_hash_and_create() {
    let Ok(base) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // 1. Create a ZIP via 7zz with progress attached.
    let src = work.path().join("payload.bin");
    fs::write(&src, vec![0x42u8; 256 * 1024]).unwrap();
    let zip_path = work.path().join("prog.zip");
    let p_create = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let eng_create = base.clone().with_extract_progress(Arc::clone(&p_create));
    eng_create
        .create(
            &zip_path,
            std::slice::from_ref(&src),
            CreateOptions {
                format: FORMATS[0],
                level: 1,
                password: None,
                headers: false,
            },
            &stop,
        )
        .unwrap();
    assert_eq!(p_create.load(Ordering::Relaxed), 100);

    // 2. Open via NativeZip reports percentage completion.
    let p_open = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let eng_open = base.clone().with_extract_progress(Arc::clone(&p_open));
    let arc = eng_open.open(&zip_path, None, &stop).unwrap();
    assert_eq!(arc.backend, BackendKind::NativeZip);
    assert_eq!(p_open.load(Ordering::Relaxed), 100);

    // 3. Test integrity reports percentage completion.
    let p_test = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let eng_test = base.clone().with_extract_progress(Arc::clone(&p_test));
    eng_test.test(&arc, None, &stop).unwrap();
    assert_eq!(p_test.load(Ordering::Relaxed), 100);

    // 4. SHA-256 hash reports percentage completion via -bsp2 without polluting stdout.
    let p_hash = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let eng_hash = base.clone().with_extract_progress(Arc::clone(&p_hash));
    let digest = eng_hash.hash(&zip_path, &stop).unwrap();
    assert_eq!(digest.len(), 64);
    assert_eq!(p_hash.load(Ordering::Relaxed), 100);

    // 5. Open a .tar.zst via NativeTar reports percentage completion.
    let tzst_path = work.path().join("prog.tar.zst");
    let tar_bytes = build_tar_bytes(&[("payload.bin", &vec![0x5Au8; 64 * 1024])]);
    {
        let mut enc =
            zstd::stream::write::Encoder::new(File::create(&tzst_path).unwrap(), 1).unwrap();
        enc.write_all(&tar_bytes).unwrap();
        enc.finish().unwrap();
    }
    let p_tar = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let eng_tar = base.with_extract_progress(Arc::clone(&p_tar));
    let tar_arc = eng_tar.open(&tzst_path, None, &stop).unwrap();
    assert_eq!(tar_arc.backend, BackendKind::NativeTar);
    assert_eq!(p_tar.load(Ordering::Relaxed), 100);
}

#[test]
fn adversarial_security_blocks_zip_slip_symlinks_hardlinks_zip_bomb_and_corruption() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // 1. Zip Slip in ZIP (../, a/../../, /abs/, C:\win\)
    let slip_zip = work.path().join("zip_slip.zip");
    write_raw_zip_entries(
        &slip_zip,
        &[
            ("../escape.txt", b"pwned1", 0),
            ("a/../../escape2.txt", b"pwned2", 0),
            ("/abs/escape3.txt", b"pwned3", 0),
            (r"C:\win\escape4.txt", b"pwned4", 0),
            ("safe.txt", b"ok", 0),
        ],
    );
    let opened_slip = engine.open(&slip_zip, None, &stop).unwrap();
    assert_eq!(opened_slip.backend, BackendKind::NativeZip);
    assert_eq!(opened_slip.hidden, 4);
    let dest_slip = work.path().join("slip_dest");
    fs::create_dir_all(&dest_slip).unwrap();
    assert!(
        engine
            .extract(&opened_slip, &dest_slip, None, None, &stop)
            .is_err()
    );
    assert!(!work.path().join("escape.txt").exists());
    assert!(!work.path().join("escape2.txt").exists());

    // 2. Zip Slip in TAR
    let slip_tar = work.path().join("tar_slip.tar");
    write_raw_tar_entries(
        &slip_tar,
        &[
            ("../tar_escape.txt", b'0', "", b"pwned"),
            ("a/../../tar_escape2.txt", b'0', "", b"pwned"),
            ("/abs/tar_escape3.txt", b'0', "", b"pwned"),
            (r"C:\win\tar_escape4.txt", b'0', "", b"pwned"),
            ("ok.txt", b'0', "", b"safe"),
        ],
    );
    let opened_tar_slip = engine.open(&slip_tar, None, &stop).unwrap();
    assert_eq!(opened_tar_slip.backend, BackendKind::NativeTar);
    assert_eq!(opened_tar_slip.hidden, 4);
    let dest_tar_slip = work.path().join("tar_slip_dest");
    fs::create_dir_all(&dest_tar_slip).unwrap();
    assert!(
        engine
            .extract(&opened_tar_slip, &dest_tar_slip, None, None, &stop)
            .is_err()
    );
    assert!(!work.path().join("tar_escape.txt").exists());

    // 3. Symlink + Hardlink escape in TAR
    let link_tar = work.path().join("link_escape.tar");
    write_raw_tar_entries(
        &link_tar,
        &[
            ("out", b'2', "/tmp", b""),
            ("out/pwned.txt", b'0', "", b"escaped"),
            ("hlink", b'1', "../../outside.txt", b""),
        ],
    );
    let opened_link_tar = engine.open(&link_tar, None, &stop).unwrap();
    assert_eq!(opened_link_tar.backend, BackendKind::NativeTar);
    let dest_link_tar = work.path().join("link_tar_dest");
    fs::create_dir_all(&dest_link_tar).unwrap();
    assert!(
        engine
            .extract(&opened_link_tar, &dest_link_tar, None, None, &stop)
            .is_err()
    );
    assert!(!Path::new("/tmp/pwned.txt").exists());

    // 4. Symlink escape in ZIP (Unix mode 0o120777 << 16)
    let link_zip = work.path().join("link_escape.zip");
    write_raw_zip_entries(
        &link_zip,
        &[
            ("out", b"/tmp", 0o120_777 << 16),
            ("out/pwned.txt", b"escaped", 0o100_644 << 16),
        ],
    );
    let opened_link_zip = engine.open(&link_zip, None, &stop).unwrap();
    assert_eq!(opened_link_zip.backend, BackendKind::NativeZip);
    let dest_link_zip = work.path().join("link_zip_dest");
    fs::create_dir_all(&dest_link_zip).unwrap();
    assert!(
        engine
            .extract(&opened_link_zip, &dest_link_zip, None, None, &stop)
            .is_err()
    );
    assert!(!Path::new("/tmp/pwned.txt").exists());

    // 5. Zip Bomb preview cutoff (64 MiB zeros compressed to ~64 KiB -> preview cuts at 512 KiB)
    let bomb_zip = work.path().join("bomb.zip");
    {
        let mut zw = ZipWriter::new(File::create(&bomb_zip).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("zeros.txt", opt).unwrap();
        let zeros = vec![b'A'; 1024 * 1024];
        for _ in 0..64 {
            zw.write_all(&zeros).unwrap();
        }
        zw.finish().unwrap();
    }
    let opened_bomb = engine.open(&bomb_zip, None, &stop).unwrap();
    assert_eq!(opened_bomb.backend, BackendKind::NativeZip);
    let t0 = Instant::now();
    let preview = engine
        .read_entry_bytes(&opened_bomb, 0, None, 512 * 1024, &stop)
        .unwrap();
    assert!(preview.truncated);
    assert_eq!(preview.data.len(), 512 * 1024);
    assert!(t0.elapsed() < Duration::from_secs(2));

    // 6. Forged ZIP header (declared uncompressed size = 10, actual Deflate payload = 64 KiB)
    let forged_zip = work.path().join("forged.zip");
    {
        let mut zw = ZipWriter::new(File::create(&forged_zip).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("deceptive.bin", opt).unwrap();
        zw.write_all(&vec![b'Z'; 64 * 1024]).unwrap();
        zw.finish().unwrap();
    }
    let mut raw = fs::read(&forged_zip).unwrap();
    // Patch uncompressed_size specifically at Local Header (+22..26) and Central Directory (+24..28).
    let fake = (10u32).to_le_bytes();
    assert_eq!(&raw[0..4], b"PK\x03\x04");
    raw[22..26].copy_from_slice(&fake);
    let cd_pos = raw
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("central directory header");
    raw[cd_pos + 24..cd_pos + 28].copy_from_slice(&fake);
    fs::write(&forged_zip, &raw).unwrap();
    let opened_forged = engine.open(&forged_zip, None, &stop).unwrap();
    assert_eq!(opened_forged.backend, BackendKind::NativeZip);
    let forged_out = work.path().join("forged_out");
    fs::create_dir_all(&forged_out).unwrap();
    assert!(
        engine
            .extract(&opened_forged, &forged_out, None, None, &stop)
            .is_err()
    );
    assert!(engine.test(&opened_forged, None, &stop).is_err());

    // 7. Bit-flip CRC corruption in ZIP
    let corrupt_zip = work.path().join("corrupt.zip");
    write_raw_zip_entries(&corrupt_zip, &[("data.bin", &[0x55u8; 4096], 0)]);
    let mut raw = fs::read(&corrupt_zip).unwrap();
    raw[60] ^= 0xFF; // flip byte inside Stored payload
    fs::write(&corrupt_zip, &raw).unwrap();
    let opened_corrupt = engine.open(&corrupt_zip, None, &stop).unwrap();
    assert_eq!(opened_corrupt.backend, BackendKind::NativeZip);
    let corrupt_out = work.path().join("corrupt_out");
    fs::create_dir_all(&corrupt_out).unwrap();
    assert!(
        engine
            .extract(&opened_corrupt, &corrupt_out, None, None, &stop)
            .is_err()
    );
    assert!(engine.test(&opened_corrupt, None, &stop).is_err());

    // 8. Truncated .zip, .tar, .tar.gz, .tar.zst all fail cleanly.
    let trunc_zip = work.path().join("trunc.zip");
    let good_bytes = fs::read(&bomb_zip).unwrap();
    fs::write(&trunc_zip, &good_bytes[..good_bytes.len() / 2]).unwrap();
    assert!(engine.open(&trunc_zip, None, &stop).is_err());

    let tar_bytes = build_tar_bytes(&[("big.bin", &vec![b'X'; 32 * 1024])]);
    let trunc_tar = work.path().join("trunc.tar");
    fs::write(&trunc_tar, &tar_bytes[..1024]).unwrap();
    assert!(engine.open(&trunc_tar, None, &stop).is_err());

    let trunc_tgz = work.path().join("trunc.tar.gz");
    {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&tar_bytes).unwrap();
        let gz = enc.finish().unwrap();
        fs::write(&trunc_tgz, &gz[..gz.len() / 2]).unwrap();
    }
    assert!(engine.open(&trunc_tgz, None, &stop).is_err());

    let trunc_tzst = work.path().join("trunc.tar.zst");
    {
        let mut enc = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
        enc.write_all(&tar_bytes).unwrap();
        let zs = enc.finish().unwrap();
        fs::write(&trunc_tzst, &zs[..zs.len() / 2]).unwrap();
    }
    assert!(engine.open(&trunc_tzst, None, &stop).is_err());
}

#[test]
fn in_flight_parallel_zip_cancellation_returns_fast_and_cleans_staging() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let zip_path = work.path().join("cancel_parallel.zip");

    // Build a 160 MiB compressed-friendly ZIP with 20 entries (8 MiB each) so extraction runs
    // across Rayon workers long enough to cancel mid-flight cleanly.
    {
        let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let chunk: Vec<u8> = (0usize..(1024 * 1024))
            .map(|i| ((i.wrapping_mul(31)) ^ (i >> 5)) as u8)
            .collect();
        for idx in 0..20 {
            zw.start_file(format!("chunk_{idx:03}.bin"), opt).unwrap();
            for _ in 0..8 {
                zw.write_all(&chunk).unwrap();
            }
        }
        zw.finish().unwrap();
    }

    let stop_open = AtomicBool::new(false);
    let archive = Arc::new(engine.open(&zip_path, None, &stop_open).unwrap());
    assert_eq!(archive.backend, BackendKind::NativeZip);

    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU8::new(0));
    let dest_parent = work.path().join("final_dest");
    fs::create_dir_all(&dest_parent).unwrap();
    let stage = temporary(Some(&dest_parent)).unwrap();
    let stage_path = stage.path().to_path_buf();

    let eng_clone = engine.clone().with_extract_progress(Arc::clone(&progress));
    let arc_clone = Arc::clone(&archive);
    let cancel_clone = Arc::clone(&cancel);
    let stage_clone = stage_path.clone();

    let handle = thread::spawn(move || {
        eng_clone.extract(&arc_clone, &stage_clone, None, None, &cancel_clone)
    });

    // Wait until progress begins (or max 200ms), then trigger cancel.
    let wait_start = Instant::now();
    while progress.load(Ordering::Relaxed) == 0 && wait_start.elapsed() < Duration::from_millis(200)
    {
        thread::sleep(Duration::from_millis(2));
    }
    let cancel_sent = Instant::now();
    cancel.store(true, Ordering::Relaxed);

    let res = handle.join().expect("rayon worker must not panic");
    let cancel_latency = cancel_sent.elapsed();
    // Drop staging just like the UI worker does on cancel/error.
    drop(stage);

    assert!(
        res.as_ref().is_err_and(|e| e.canceled) || res.is_ok(),
        "unexpected non-cancel error: {res:?}"
    );
    if res.is_err() {
        assert!(
            cancel_latency < Duration::from_millis(300),
            "parallel cancel took too long: {cancel_latency:?}"
        );
    }
    // Staging directory is 100% gone and destination has zero leaked files.
    assert!(!stage_path.exists());
    assert_eq!(fs::read_dir(&dest_parent).unwrap().count(), 0);
}

#[test]
#[ignore = "stress"]
fn stress_zip_10000_entries_list_preview_and_parallel_extract() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let zip_path = work.path().join("stress_10k.zip");
    {
        let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..10_000usize {
            let folder = i / 100;
            let name = format!("dir_{folder:03}/file_{i:05}.txt");
            zw.start_file(name, opt).unwrap();
            let payload = format!("entry={i} payload=mithrilzip-hybrid-engine\n");
            zw.write_all(payload.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }

    let stop = AtomicBool::new(false);
    let t_open = Instant::now();
    let archive = engine.open(&zip_path, None, &stop).unwrap();
    let open_ms = t_open.elapsed().as_millis();
    assert_eq!(archive.backend, BackendKind::NativeZip);
    assert_eq!(archive.file_count, 10_000);
    println!("[stress 10k zip] open/list={open_ms} ms");

    let target_id = archive
        .entries
        .iter()
        .position(|e| e.path == "dir_077/file_07777.txt")
        .unwrap();
    let t_prev = Instant::now();
    let prev = engine
        .read_entry_bytes(&archive, target_id, None, 4096, &stop)
        .unwrap();
    let prev_us = t_prev.elapsed().as_micros();
    assert_eq!(prev.data, b"entry=7777 payload=mithrilzip-hybrid-engine\n");
    println!("[stress 10k zip] preview={prev_us} us");

    let out = work.path().join("out_10k");
    fs::create_dir_all(&out).unwrap();
    let t_ext = Instant::now();
    engine.extract(&archive, &out, None, None, &stop).unwrap();
    let ext_ms = t_ext.elapsed().as_millis();
    println!("[stress 10k zip] parallel extract={ext_ms} ms");

    assert_eq!(
        fs::read_to_string(out.join("dir_099/file_09999.txt")).unwrap(),
        "entry=9999 payload=mithrilzip-hybrid-engine\n"
    );
    engine.test(&archive, None, &stop).unwrap();
}

#[test]
#[ignore = "stress"]
fn stress_streaming_large_200mb_zip_and_tar_zst() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);
    let total_size: u64 = 208 * 1024 * 1024;
    let block: Vec<u8> = (0usize..(1024 * 1024))
        .map(|i| ((i.wrapping_mul(17)) ^ (i >> 7)) as u8)
        .collect();
    let mut expected_crc = crc32fast::Hasher::new();
    for _ in 0..208 {
        expected_crc.update(&block);
    }
    let expected_crc = expected_crc.finalize();

    // 1. 208 MiB ZIP
    let zip_path = work.path().join("large_208mb.zip");
    {
        let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("big_blob.bin", opt).unwrap();
        for _ in 0..208 {
            zw.write_all(&block).unwrap();
        }
        zw.finish().unwrap();
    }
    let zip_arc = engine.open(&zip_path, None, &stop).unwrap();
    assert_eq!(zip_arc.backend, BackendKind::NativeZip);
    let zip_out = work.path().join("out_large_zip");
    fs::create_dir_all(&zip_out).unwrap();
    let t0 = Instant::now();
    engine
        .extract(&zip_arc, &zip_out, None, None, &stop)
        .unwrap();
    println!(
        "[stress 208MiB zip] extract={} ms",
        t0.elapsed().as_millis()
    );
    let extracted_file = zip_out.join("big_blob.bin");
    assert_eq!(fs::metadata(&extracted_file).unwrap().len(), total_size);
    let mut hasher = crc32fast::Hasher::new();
    let mut f = File::open(&extracted_file).unwrap();
    let mut rbuf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut rbuf).unwrap();
        if n == 0 {
            break;
        }
        hasher.update(&rbuf[..n]);
    }
    assert_eq!(hasher.finalize(), expected_crc);
    engine.test(&zip_arc, None, &stop).unwrap();

    // 2. 208 MiB TAR.ZST
    let tzst_path = work.path().join("large_208mb.tar.zst");
    {
        let enc = zstd::stream::write::Encoder::new(File::create(&tzst_path).unwrap(), 1).unwrap();
        let mut builder = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.set_size(total_size);
        header.set_mode(0o644);
        header.set_mtime(1_700_000_000);
        header.set_cksum();
        let src_file = File::open(&extracted_file).unwrap();
        builder
            .append_data(&mut header, "big_blob.bin", src_file)
            .unwrap();
        let enc = builder.into_inner().unwrap();
        enc.finish().unwrap();
    }
    let tzst_arc = engine.open(&tzst_path, None, &stop).unwrap();
    assert_eq!(tzst_arc.backend, BackendKind::NativeTar);
    let tzst_out = work.path().join("out_large_tzst");
    fs::create_dir_all(&tzst_out).unwrap();
    let t1 = Instant::now();
    engine
        .extract(&tzst_arc, &tzst_out, None, None, &stop)
        .unwrap();
    println!(
        "[stress 208MiB tar.zst] extract={} ms",
        t1.elapsed().as_millis()
    );
    assert_eq!(
        fs::metadata(tzst_out.join("big_blob.bin")).unwrap().len(),
        total_size
    );
    engine.test(&tzst_arc, None, &stop).unwrap();
}

#[test]
#[ignore = "stress"]
fn stress_frenetic_100_quick_previews_in_zip() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let zip_path = work.path().join("frenetic_5k.zip");
    {
        let mut zw = ZipWriter::new(File::create(&zip_path).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..5_000usize {
            zw.start_file(format!("files/item_{i:04}.txt"), opt)
                .unwrap();
            zw.write_all(format!("line for item {i}\n").repeat(20).as_bytes())
                .unwrap();
        }
        zw.finish().unwrap();
    }

    let stop = AtomicBool::new(false);
    let archive = engine.open(&zip_path, None, &stop).unwrap();
    assert_eq!(archive.backend, BackendKind::NativeZip);
    let file_ids: Vec<usize> = archive
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.directory)
        .map(|(id, _)| id)
        .collect();

    let t0 = Instant::now();
    for step in 0..100usize {
        let id = file_ids[(step * 47) % file_ids.len()];
        let preview = engine
            .read_entry_bytes(&archive, id, None, 4096, &stop)
            .unwrap();
        assert!(!preview.data.is_empty());
    }
    let elapsed_ms = t0.elapsed().as_millis();
    println!("[stress 100 rapid previews in 5k zip] total={elapsed_ms} ms");
    assert!(
        elapsed_ms < 2_000,
        "100 zero-spawn native ZIP previews should complete well under 2s (took {elapsed_ms}ms)"
    );
}

fn compress_stream(kind: &str, data: &[u8]) -> Vec<u8> {
    match kind {
        "gz" => {
            let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        }
        "bz2" => {
            let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        }
        "xz" => {
            let mut enc =
                lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1))
                    .unwrap();
            enc.write_all(data).unwrap();
            enc.finish().unwrap()
        }
        other => panic!("unknown codec {other}"),
    }
}

#[test]
fn pure_rust_gz_bz2_xz_streams_round_trip_fallback_truncation_and_traversal() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let files: Vec<(&str, Vec<u8>)> = vec![
        ("docs/readme.txt", b"Pure-Rust stream codecs!\n".to_vec()),
        (
            "data/big.txt",
            "linha repetida ação\n".repeat(500).into_bytes(),
        ),
        ("empty.txt", Vec::new()),
    ];
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let tar_bytes = build_tar_bytes(&refs);
    let expected: BTreeMap<String, (u64, u32, Vec<u8>)> = files
        .iter()
        .map(|(k, v)| {
            (
                (*k).to_owned(),
                (v.len() as u64, crc32fast::hash(v), v.clone()),
            )
        })
        .collect();

    for (kind, tar_name) in [
        ("bz2", "sample.tar.bz2"),
        ("bz2", "sample.tbz2"),
        ("xz", "sample.tar.xz"),
        ("xz", "sample.txz"),
        ("gz", "sample.tgz"),
    ] {
        let path = work.path().join(tar_name);
        fs::write(&path, compress_stream(kind, &tar_bytes)).unwrap();
        let archive = engine.open(&path, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeTar, "{tar_name}");
        assert_eq!(archive.file_count, 3, "{tar_name}");
        let out = work.path().join(format!("out_{tar_name}"));
        fs::create_dir_all(&out).unwrap();
        engine.extract(&archive, &out, None, None, &stop).unwrap();
        assert_eq!(collect_tree_hashes(&out), expected, "{tar_name}");
        engine.test(&archive, None, &stop).unwrap();

        // Truncated stream fails cleanly.
        let bytes = fs::read(&path).unwrap();
        let trunc = work.path().join(format!("trunc_{tar_name}"));
        fs::write(&trunc, &bytes[..bytes.len() / 2]).unwrap();
        assert!(
            engine.open(&trunc, None, &stop).is_err(),
            "trunc {tar_name}"
        );
    }

    // Standalone single-file streams.
    let payload = b"Standalone stream payload 1234567890!".repeat(200);
    for (kind, name) in [
        ("gz", "report.log.gz"),
        ("bz2", "report.log.bz2"),
        ("xz", "report.log.xz"),
    ] {
        let path = work.path().join(name);
        fs::write(&path, compress_stream(kind, &payload)).unwrap();
        let archive = engine.open(&path, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeTar, "{name}");
        assert!(!archive.editable);
        assert_eq!(archive.file_count, 1);
        assert_eq!(archive.entries[0].path, "report.log");
        let out = work.path().join(format!("out_{name}"));
        fs::create_dir_all(&out).unwrap();
        engine.extract(&archive, &out, None, None, &stop).unwrap();
        assert_eq!(fs::read(out.join("report.log")).unwrap(), payload);
        engine.test(&archive, None, &stop).unwrap();
        let preview = engine
            .read_entry_bytes(&archive, 0, None, 8, &stop)
            .unwrap();
        assert!(preview.truncated);
        assert_eq!(preview.data, &payload[..8]);

        let bytes = fs::read(&path).unwrap();
        let trunc = work.path().join(format!("trunc_{name}"));
        fs::write(&trunc, &bytes[..bytes.len() / 2]).unwrap();
        assert!(engine.open(&trunc, None, &stop).is_err(), "trunc {name}");
    }

    // Extension/magic mismatch never reaches the native stream backend (7-Zip fallback).
    let mismatch = work.path().join("actually_gzip.bz2");
    fs::write(&mismatch, compress_stream("gz", &payload)).unwrap();
    assert_eq!(
        mithrilzip::archive::probe_backend(&mismatch),
        BackendKind::SevenZip
    );
    let plain_named = work.path().join("not_really.xz");
    fs::write(&plain_named, b"plain text, no xz magic").unwrap();
    assert_eq!(
        mithrilzip::archive::probe_backend(&plain_named),
        BackendKind::SevenZip
    );

    // Path traversal inside .tar.bz2 / .tar.xz is blocked at extraction.
    let slip_tar = work.path().join("slip.tar");
    write_raw_tar_entries(
        &slip_tar,
        &[
            ("../stream_escape.txt", b'0', "", b"pwned"),
            ("ok.txt", b'0', "", b"safe"),
        ],
    );
    let slip_bytes = fs::read(&slip_tar).unwrap();
    for (kind, name) in [("bz2", "slip.tar.bz2"), ("xz", "slip.tar.xz")] {
        let path = work.path().join(name);
        fs::write(&path, compress_stream(kind, &slip_bytes)).unwrap();
        let archive = engine.open(&path, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeTar);
        let dest = work.path().join(format!("dest_{name}"));
        fs::create_dir_all(&dest).unwrap();
        assert!(engine.extract(&archive, &dest, None, None, &stop).is_err());
        assert!(!work.path().join("stream_escape.txt").exists());
    }
}

#[test]
fn adversarial_path_link_reserved_names_and_ads_hardening() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // 1. Symlink and hardlink escaping destination inside .tar.bz2 and .tar.xz must be blocked.
    let link_tar = work.path().join("escape_links.tar");
    write_raw_tar_entries(
        &link_tar,
        &[
            ("dir/sym", b'2', "../../outside.txt", b""),
            ("dir/hard", b'1', "../outside.txt", b""),
            ("ok.txt", b'0', "", b"safe"),
        ],
    );
    let link_bytes = fs::read(&link_tar).unwrap();
    for (kind, name) in [
        ("bz2", "escape_links.tar.bz2"),
        ("xz", "escape_links.tar.xz"),
    ] {
        let path = work.path().join(name);
        fs::write(&path, compress_stream(kind, &link_bytes)).unwrap();
        let archive = engine.open(&path, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeTar);
        let dest = work.path().join(format!("dest_{name}"));
        fs::create_dir_all(&dest).unwrap();
        assert!(
            engine.extract(&archive, &dest, None, None, &stop).is_err(),
            "{name} should reject escaping symlink/hardlink"
        );
    }

    // 2. Cross-platform hostile prefixes (\\?\ extended paths) must be rejected/hidden everywhere.
    let cross_platform_hostile = [r"\\?\C:\Windows\evil.txt", r"\\?\evil.txt"];
    for (idx, bad) in cross_platform_hostile.iter().enumerate() {
        let zip_path = work.path().join(format!("hostile_prefix_{idx}.zip"));
        write_raw_zip_entries(&zip_path, &[(bad, b"x", 0o100_644 << 16)]);
        let archive = engine.open(&zip_path, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeZip);
        let dest = work.path().join(format!("dest_zip_prefix_{idx}"));
        fs::create_dir_all(&dest).unwrap();
        let res = engine.extract(&archive, &dest, None, None, &stop);
        assert!(
            res.is_err() || archive.hidden > 0,
            "ZIP entry {bad:?} must be rejected or hidden"
        );
    }

    let tar_prefix = work.path().join("hostile_prefix.tar");
    let tar_prefix_items: Vec<(&str, u8, &str, &[u8])> = cross_platform_hostile
        .iter()
        .map(|&n| (n, b'0', "", b"x".as_slice()))
        .collect();
    write_raw_tar_entries(&tar_prefix, &tar_prefix_items);
    let txz_prefix = work.path().join("hostile_prefix.tar.xz");
    fs::write(
        &txz_prefix,
        compress_stream("xz", &fs::read(&tar_prefix).unwrap()),
    )
    .unwrap();
    let archive = engine.open(&txz_prefix, None, &stop).unwrap();
    assert_eq!(archive.backend, BackendKind::NativeTar);
    let dest = work.path().join("dest_hostile_prefix_txz");
    fs::create_dir_all(&dest).unwrap();
    assert!(
        engine.extract(&archive, &dest, None, None, &stop).is_err(),
        "hostile_prefix.tar.xz must reject \\\\?\\ paths"
    );

    // 3. Windows-only extraction rules: reserved device names (CON, NUL, AUX, PRN, COM1, LPT1)
    // and Alternate Data Streams (:). Cross-platform unit coverage lives in `listing::tests`.
    #[cfg(windows)]
    {
        let windows_hostile = [
            "CON",
            "NUL",
            "AUX",
            "PRN",
            "COM1",
            "LPT1",
            "sub/con.txt",
            "sub/NUL.log",
            "safe.txt:Zone.Identifier",
            "payload.txt:hidden.exe",
        ];
        for (idx, bad) in windows_hostile.iter().enumerate() {
            let zip_path = work.path().join(format!("hostile_win_{idx}.zip"));
            write_raw_zip_entries(&zip_path, &[(bad, b"x", 0o100_644 << 16)]);
            let archive = engine.open(&zip_path, None, &stop).unwrap();
            assert_eq!(archive.backend, BackendKind::NativeZip);
            let dest = work.path().join(format!("dest_zip_win_{idx}"));
            fs::create_dir_all(&dest).unwrap();
            let res = engine.extract(&archive, &dest, None, None, &stop);
            assert!(
                res.is_err() || archive.hidden > 0,
                "ZIP entry {bad:?} must be rejected on Windows"
            );
        }

        let tar_win = work.path().join("hostile_win.tar");
        let tar_win_items: Vec<(&str, u8, &str, &[u8])> = windows_hostile
            .iter()
            .map(|&n| (n, b'0', "", b"x".as_slice()))
            .collect();
        write_raw_tar_entries(&tar_win, &tar_win_items);
        let txz_win = work.path().join("hostile_win.tar.xz");
        fs::write(
            &txz_win,
            compress_stream("xz", &fs::read(&tar_win).unwrap()),
        )
        .unwrap();
        let archive = engine.open(&txz_win, None, &stop).unwrap();
        assert_eq!(archive.backend, BackendKind::NativeTar);
        let dest = work.path().join("dest_hostile_win_txz");
        fs::create_dir_all(&dest).unwrap();
        assert!(
            engine.extract(&archive, &dest, None, None, &stop).is_err(),
            "hostile_win.tar.xz must reject Windows reserved names / ADS"
        );
    }
}

#[test]
fn native_sevenz_listing_preview_extract_and_fallbacks() {
    let Ok(engine) = Engine::discover() else {
        return;
    };
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // Build a deterministic source tree with nested dirs, binary/text files, and an empty file.
    let src = work.path().join("src_7z");
    fs::create_dir_all(src.join("docs/sub")).unwrap();
    let alpha_data = b"alpha payload line 1\nalpha payload line 2\n".repeat(64);
    let beta_data: Vec<u8> = (0u8..=255).cycle().take(32 * 1024).collect();
    fs::write(src.join("alpha.txt"), &alpha_data).unwrap();
    fs::write(src.join("docs/sub/beta.bin"), &beta_data).unwrap();
    fs::write(src.join("empty.txt"), b"").unwrap();

    let sevenz_fmt = FORMATS.iter().find(|f| f.kind == "7z").copied().unwrap();

    // 1. Non-solid .7z: native listing, native preview (full + truncated + empty), native extract & test.
    let nonsolid = work.path().join("nonsolid.7z");
    engine
        .create_with_settings(
            &nonsolid,
            &[
                src.join("alpha.txt"),
                src.join("docs"),
                src.join("empty.txt"),
            ],
            CreateOptions {
                format: sevenz_fmt,
                level: 5,
                password: None,
                headers: false,
            },
            CreateSettings {
                verify: false,
                solid: Some(false),
                volume_bytes: None,
            },
            &stop,
        )
        .unwrap();

    assert_eq!(
        mithrilzip::archive::probe_backend(&nonsolid),
        BackendKind::NativeSevenZip
    );
    let ns_arc = engine.open(&nonsolid, None, &stop).unwrap();
    assert_eq!(ns_arc.backend, BackendKind::NativeSevenZip);
    assert_eq!(ns_arc.format, "7z");
    assert!(!ns_arc.encrypted);
    assert_eq!(ns_arc.file_count, 3);

    let alpha_id = ns_arc
        .entries
        .iter()
        .position(|e| e.path == "alpha.txt")
        .unwrap();
    let empty_id = ns_arc
        .entries
        .iter()
        .position(|e| e.path == "empty.txt")
        .unwrap();

    let full_prev = engine
        .read_entry_bytes(&ns_arc, alpha_id, None, 1024 * 1024, &stop)
        .unwrap();
    assert!(!full_prev.truncated);
    assert_eq!(full_prev.data, alpha_data);

    let trunc_prev = engine
        .read_entry_bytes(&ns_arc, alpha_id, None, 16, &stop)
        .unwrap();
    assert!(trunc_prev.truncated);
    assert_eq!(trunc_prev.data, &alpha_data[..16]);

    let empty_prev = engine
        .read_entry_bytes(&ns_arc, empty_id, None, 64, &stop)
        .unwrap();
    assert!(!empty_prev.truncated);
    assert!(empty_prev.data.is_empty());

    // Non-solid extraction & integrity test run natively in Auto mode.
    let ns_out = work.path().join("out_nonsolid");
    fs::create_dir_all(&ns_out).unwrap();
    engine.extract(&ns_arc, &ns_out, None, None, &stop).unwrap();
    assert_eq!(fs::read(ns_out.join("alpha.txt")).unwrap(), alpha_data);
    assert_eq!(
        fs::read(ns_out.join("docs/sub/beta.bin")).unwrap(),
        beta_data
    );
    assert_eq!(fs::read(ns_out.join("empty.txt")).unwrap(), b"");
    engine.test(&ns_arc, None, &stop).unwrap();

    // 2. Solid .7z: native listing & shallow preview; Auto mode delegates extraction cleanly to 7zz,
    //    while SevenZipExtractMode::Native extracts natively with identical byte-for-byte output.
    let solid = work.path().join("solid.7z");
    engine
        .create_with_settings(
            &solid,
            &[
                src.join("alpha.txt"),
                src.join("docs"),
                src.join("empty.txt"),
            ],
            CreateOptions {
                format: sevenz_fmt,
                level: 5,
                password: None,
                headers: false,
            },
            CreateSettings {
                verify: false,
                solid: Some(true),
                volume_bytes: None,
            },
            &stop,
        )
        .unwrap();

    let solid_arc = engine.open(&solid, None, &stop).unwrap();
    assert_eq!(solid_arc.backend, BackendKind::NativeSevenZip);
    let beta_id = solid_arc
        .entries
        .iter()
        .position(|e| e.path == "docs/sub/beta.bin")
        .unwrap();
    let solid_prev = engine
        .read_entry_bytes(&solid_arc, beta_id, None, 128, &stop)
        .unwrap();
    assert!(solid_prev.truncated);
    assert_eq!(solid_prev.data, &beta_data[..128]);

    let solid_auto_out = work.path().join("out_solid_auto");
    fs::create_dir_all(&solid_auto_out).unwrap();
    engine
        .extract(&solid_arc, &solid_auto_out, None, None, &stop)
        .unwrap();
    assert_eq!(
        fs::read(solid_auto_out.join("docs/sub/beta.bin")).unwrap(),
        beta_data
    );

    let native_engine = engine
        .clone()
        .with_sevenz_extract_mode(mithrilzip::archive::SevenZipExtractMode::Native);
    let solid_native_out = work.path().join("out_solid_native");
    fs::create_dir_all(&solid_native_out).unwrap();
    native_engine
        .extract(&solid_arc, &solid_native_out, Some(&[beta_id]), None, &stop)
        .unwrap();
    assert_eq!(
        fs::read(solid_native_out.join("docs/sub/beta.bin")).unwrap(),
        beta_data
    );
    native_engine.test(&solid_arc, None, &stop).unwrap();

    // 3. Encrypted .7z (unencrypted headers): listing is native with encrypted=true;
    //    preview/extract/test cleanly fall back to 7zz with the password.
    let enc_data = work.path().join("enc_data.7z");
    engine
        .create(
            &enc_data,
            &[src.join("alpha.txt")],
            CreateOptions {
                format: sevenz_fmt,
                level: 3,
                password: Some("secret-7z"),
                headers: false,
            },
            &stop,
        )
        .unwrap();
    let enc_arc = engine.open(&enc_data, None, &stop).unwrap();
    assert_eq!(enc_arc.backend, BackendKind::NativeSevenZip);
    assert!(enc_arc.encrypted);
    let enc_id = enc_arc
        .entries
        .iter()
        .position(|e| e.path == "alpha.txt")
        .unwrap();
    assert!(enc_arc.entries[enc_id].encrypted);
    assert!(
        engine
            .read_entry_bytes(&enc_arc, enc_id, None, 64, &stop)
            .unwrap_err()
            .needs_password
    );
    let enc_prev = engine
        .read_entry_bytes(&enc_arc, enc_id, Some("secret-7z"), 32, &stop)
        .unwrap();
    assert_eq!(enc_prev.data, &alpha_data[..32]);
    let enc_out = work.path().join("out_enc_data");
    fs::create_dir_all(&enc_out).unwrap();
    engine
        .extract(&enc_arc, &enc_out, None, Some("secret-7z"), &stop)
        .unwrap();
    assert_eq!(fs::read(enc_out.join("alpha.txt")).unwrap(), alpha_data);

    // 4. Encrypted headers .7z (-mhe=on): native open falls back transparently to 7zz.
    let enc_hdr = work.path().join("enc_headers.7z");
    engine
        .create(
            &enc_hdr,
            &[src.join("alpha.txt")],
            CreateOptions {
                format: sevenz_fmt,
                level: 3,
                password: Some("header-secret"),
                headers: true,
            },
            &stop,
        )
        .unwrap();
    assert!(
        engine
            .open(&enc_hdr, None, &stop)
            .unwrap_err()
            .needs_password
    );
    let enc_hdr_arc = engine.open(&enc_hdr, Some("header-secret"), &stop).unwrap();
    assert_eq!(enc_hdr_arc.backend, BackendKind::SevenZip);
    assert!(enc_hdr_arc.encrypted);

    // 5. Truncated .7z is rejected cleanly (never silent success).
    let raw_7z = fs::read(&nonsolid).unwrap();
    let trunc_7z = work.path().join("truncated.7z");
    fs::write(&trunc_7z, &raw_7z[..raw_7z.len() / 2]).unwrap();
    assert!(engine.open(&trunc_7z, None, &stop).is_err());

    // 6. Cancellation before preview/extract returns canceled=true.
    let canceled = AtomicBool::new(true);
    assert!(
        engine
            .read_entry_bytes(&ns_arc, alpha_id, None, 64, &canceled)
            .unwrap_err()
            .canceled
    );
    let cancel_out = work.path().join("out_cancel");
    fs::create_dir_all(&cancel_out).unwrap();
    assert!(
        native_engine
            .extract(&ns_arc, &cancel_out, None, None, &canceled)
            .unwrap_err()
            .canceled
    );

    // 7. BCJ2-filtered .7z lists natively and falls back cleanly to 7zz for preview/extract.
    let seven_z_bin = std::env::var_os("MITHRILZIP_7ZIP")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".local/lib/mithrilzip/engine/7zz"))
                .filter(|p| p.is_file())
        })
        .unwrap_or_else(|| PathBuf::from("7z"));
    let bcj2_7z = work.path().join("bcj2.7z");
    if std::process::Command::new(&seven_z_bin)
        .args([
            "a", "-t7z", "-m0=BCJ2", "-m1=LZMA", "-m2=LZMA", "-m3=LZMA", "-mb0:1", "-mb0s1:2",
            "-mb0s2:3", "-y", "--",
        ])
        .arg(&bcj2_7z)
        .arg(src.join("docs/sub/beta.bin"))
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let bcj2_arc = engine.open(&bcj2_7z, None, &stop).unwrap();
        assert_eq!(bcj2_arc.backend, BackendKind::NativeSevenZip);
        let id = bcj2_arc
            .entries
            .iter()
            .position(|e| e.path == "beta.bin")
            .unwrap();
        let prev = engine
            .read_entry_bytes(&bcj2_arc, id, None, 64, &stop)
            .unwrap();
        assert_eq!(prev.data, &beta_data[..64]);
        let bcj2_out = work.path().join("out_bcj2");
        fs::create_dir_all(&bcj2_out).unwrap();
        native_engine
            .extract(&bcj2_arc, &bcj2_out, None, None, &stop)
            .unwrap();
        assert_eq!(fs::read(bcj2_out.join("beta.bin")).unwrap(), beta_data);
    }

    // 8. Symlink stored inside .7z (-snl) is flagged special and blocked from preview & extract.
    #[cfg(unix)]
    {
        let sym_src = work.path().join("sym_src");
        fs::create_dir_all(&sym_src).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", sym_src.join("escape_link")).unwrap();
        fs::write(sym_src.join("safe.txt"), b"ok").unwrap();
        let sym_7z = work.path().join("symlink.7z");
        if std::process::Command::new(&seven_z_bin)
            .args(["a", "-t7z", "-snl", "-y", "--"])
            .arg(&sym_7z)
            .arg(".")
            .current_dir(&sym_src)
            .output()
            .is_ok_and(|o| o.status.success())
        {
            let sym_arc = engine.open(&sym_7z, None, &stop).unwrap();
            assert_eq!(sym_arc.backend, BackendKind::NativeSevenZip);
            let sym_id = sym_arc
                .entries
                .iter()
                .position(|e| e.path == "escape_link")
                .unwrap();
            assert!(sym_arc.entries[sym_id].is_special());
            assert!(
                engine
                    .read_entry_bytes(&sym_arc, sym_id, None, 64, &stop)
                    .is_err()
            );
            let sym_out = work.path().join("out_sym");
            fs::create_dir_all(&sym_out).unwrap();
            assert!(
                native_engine
                    .extract(&sym_arc, &sym_out, None, None, &stop)
                    .is_err()
            );
        }
    }
}
