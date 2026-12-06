use mithrilzip::archive::{CreateOptions, Engine, FORMATS, temporary};
use mithrilzip::performance::{Controller, Profile};
use std::{fs, path::PathBuf, sync::atomic::AtomicBool};

fn engine() -> Engine {
    Engine::discover().expect("set MITHRILZIP_7ZIP to the complete 7-Zip CLI")
}

#[test]
fn performance_budget_preserves_compression_and_batch_outputs() {
    let performance = Controller::new(Profile::Background);
    let engine = engine().with_performance(performance.clone());
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let sample = work.path().join("first.txt");
    let another = work.path().join("second.txt");
    fs::write(&sample, "first payload").unwrap();
    fs::write(&another, "second payload").unwrap();
    let zip = work.path().join("zip-test.zip");
    let seven = work.path().join("seven-test.7z");
    for (path, format) in [(&zip, FORMATS[0]), (&seven, FORMATS[1])] {
        engine
            .create(
                path,
                std::slice::from_ref(&sample),
                CreateOptions {
                    format,
                    level: 5,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let archive = engine.open(path, None, &stop).unwrap();
        engine
            .add(&archive, std::slice::from_ref(&another), None, &stop)
            .unwrap();
    }
    let destination = temporary(None).unwrap();
    let results = mithrilzip::batch::extract_pair(
        &engine,
        [&zip, &seven],
        destination.path(),
        &performance,
        &stop,
    );
    for result in results {
        let output = result.unwrap().destination;
        assert_eq!(
            fs::read_to_string(output.join("first.txt")).unwrap(),
            "first payload"
        );
        assert_eq!(
            fs::read_to_string(output.join("second.txt")).unwrap(),
            "second payload"
        );
    }
}

#[test]
fn copies_only_the_selected_entry_in_each_writable_format() {
    let engine = engine();
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let docs = work.path().join("Documentos");
    fs::create_dir_all(docs.join("Vazia")).unwrap();
    fs::write(docs.join("Relatório [1].txt"), "Selecionado").unwrap();
    fs::write(docs.join("vizinho.txt"), "Vizinho").unwrap();
    let root = work.path().join("@nota.txt");
    fs::write(&root, "Raiz").unwrap();

    for format in FORMATS {
        let archive_path = work.path().join(format!("coleção.{}", format.suffix));
        let options = CreateOptions {
            format,
            level: 5,
            password: None,
            headers: false,
        };
        engine
            .create(&archive_path, &[docs.clone(), root.clone()], options, &stop)
            .unwrap();
        let archive = engine.open(&archive_path, None, &stop).unwrap();
        let selected = archive
            .children("Documentos")
            .iter()
            .copied()
            .find(|id| archive.entries[*id].name() == "Relatório [1].txt")
            .unwrap();
        let output = temporary(None).unwrap();
        let files = engine
            .extract(&archive, output.path(), Some(&[selected]), None, &stop)
            .unwrap();
        assert_eq!(files.len(), 1, "{}", format.label);
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), "Selecionado");
        assert!(!output.path().join("Documentos/vizinho.txt").exists());
        assert!(!output.path().join("@nota.txt").exists());

        let all = temporary(None).unwrap();
        engine
            .extract(&archive, all.path(), None, None, &stop)
            .unwrap();
        assert!(all.path().join("Documentos/Vazia").is_dir());
        assert_eq!(
            fs::read_to_string(all.path().join("@nota.txt")).unwrap(),
            "Raiz"
        );
        engine.test(&archive, None, &stop).unwrap();
    }
}

#[test]
fn encrypted_archives_keep_protection_after_edits() {
    let engine = engine();
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let one = work.path().join("original.txt");
    let two = work.path().join("novo.txt");
    fs::write(&one, "Origem").unwrap();
    fs::write(&two, "Adição").unwrap();

    for (format, secret) in [(FORMATS[0], "Teste 42!"), (FORMATS[1], "Ação 42!")] {
        let path = work.path().join(format!("protegido.{}", format.suffix));
        let options = CreateOptions {
            format,
            level: 5,
            password: Some(secret),
            headers: true,
        };
        engine
            .create(&path, std::slice::from_ref(&one), options, &stop)
            .unwrap();
        let archive = engine.open(&path, Some(secret), &stop).unwrap();
        assert!(
            engine
                .test(&archive, Some("incorreta"), &stop)
                .unwrap_err()
                .needs_password
        );
        engine
            .add(&archive, std::slice::from_ref(&two), Some(secret), &stop)
            .unwrap();
        let archive = engine.open(&path, Some(secret), &stop).unwrap();
        let added = archive
            .children("")
            .iter()
            .copied()
            .find(|id| archive.entries[*id].name() == "novo.txt")
            .unwrap();
        assert!(archive.entries[added].encrypted);
        engine.test(&archive, Some(secret), &stop).unwrap();
        engine
            .delete(&archive, &[added], Some(secret), &stop)
            .unwrap();
        let archive = engine.open(&path, Some(secret), &stop).unwrap();
        assert_eq!(archive.file_count, 1);
    }
}

#[test]
fn calculates_sha256_and_can_read_rar5() {
    let engine = engine();
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let sample = work.path().join("sample.txt");
    fs::write(&sample, "abc").unwrap();
    assert_eq!(
        engine.hash(&sample, &stop).unwrap().to_ascii_lowercase(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    if let Some(path) = std::env::var_os("MITHRILZIP_TEST_RAR5") {
        let rar = engine.open(&PathBuf::from(path), None, &stop).unwrap();
        let output = temporary(None).unwrap();
        let files = engine
            .extract(&rar, output.path(), None, None, &stop)
            .unwrap();
        assert_eq!(
            fs::read_to_string(&files[0]).unwrap(),
            "hello libarchive test suite!\n"
        );
        engine.test(&rar, None, &stop).unwrap();
    }
}

#[test]
fn batch_extracts_mixed_archives_without_overwriting_or_publishing_failures() {
    use mithrilzip::batch::{extract_archive, thread_budget};

    let engine = engine().with_extract_threads(thread_budget(Some(2)));
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let source = work.path().join("Report.txt");
    let destination = work.path().join("Output");
    fs::create_dir_all(destination.join("April")).unwrap();
    fs::write(destination.join("April/keep.txt"), "Existing").unwrap();
    fs::write(&source, "Batch fixture").unwrap();
    let zip = work.path().join("April.zip");
    let seven = work.path().join("April.7z");
    let broken = work.path().join("Broken.zip");
    fs::write(&broken, "Invalid archive fixture").unwrap();
    let protected = work.path().join("Private.7z");
    for (path, format, password) in [
        (&zip, FORMATS[0], None),
        (&seven, FORMATS[1], None),
        (&protected, FORMATS[1], Some("Demo password")),
    ] {
        engine
            .create(
                path,
                std::slice::from_ref(&source),
                CreateOptions {
                    format,
                    level: 3,
                    password,
                    headers: true,
                },
                &stop,
            )
            .unwrap();
    }

    for (path, name) in [(&zip, "April (2)"), (&seven, "April (3)")] {
        let output = extract_archive(&engine, path, &destination, None, &stop).unwrap();
        assert_eq!(output.destination, destination.join(name));
        assert_eq!(
            fs::read_to_string(output.destination.join("Report.txt")).unwrap(),
            "Batch fixture"
        );
    }
    assert!(extract_archive(&engine, &broken, &destination, None, &stop).is_err());
    assert!(
        extract_archive(&engine, &protected, &destination, None, &stop)
            .unwrap_err()
            .needs_password
    );
    assert!(!destination.join("Broken").exists());
    assert!(!destination.join("Private").exists());
    let output = extract_archive(
        &engine,
        &protected,
        &destination,
        Some("Demo password"),
        &stop,
    )
    .unwrap();
    assert_eq!(output.destination, destination.join("Private"));
    assert_eq!(
        fs::read_to_string(destination.join("April/keep.txt")).unwrap(),
        "Existing"
    );
    assert!(
        extract_archive(&engine, &zip, &destination, None, &AtomicBool::new(true))
            .unwrap_err()
            .canceled
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 4);
}

#[test]
fn creates_and_verifies_zip_and_7z_volumes_before_publishing() {
    use mithrilzip::archive::CreateSettings;

    let engine = engine();
    let cancel = AtomicBool::new(false);
    let work = temporary(None).unwrap();
    let source = work.path().join("media.bin");
    let bytes = vec![42; 12_000];
    fs::write(&source, &bytes).unwrap();
    for format in [FORMATS[0], FORMATS[1]] {
        let target = work.path().join(format!("session.{}", format.suffix));
        let first = engine
            .create_with_settings(
                &target,
                std::slice::from_ref(&source),
                CreateOptions {
                    format,
                    level: 0,
                    password: None,
                    headers: false,
                },
                CreateSettings {
                    verify: true,
                    solid: Some(false),
                    volume_bytes: Some(4_096),
                },
                &cancel,
            )
            .unwrap();
        let folder = first.parent().unwrap();
        assert_eq!(
            folder.file_name().unwrap().to_string_lossy(),
            format!("session.{}.volumes", format.suffix)
        );
        assert!(!target.exists());
        assert!(fs::read_dir(folder).unwrap().count() >= 3);
        let archive = engine.open(&first, None, &cancel).unwrap();
        let output = temporary(None).unwrap();
        engine
            .extract(&archive, output.path(), None, None, &cancel)
            .unwrap();
        assert_eq!(fs::read(output.path().join("media.bin")).unwrap(), bytes);
    }
}

fn build_stored_zip_with_entry_name(name: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let crc = crc32_ieee(payload);
    let local_offset = out.len() as u32;
    // Local file header
    out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(payload);

    let cd_offset = out.len() as u32;
    // Central directory header
    out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&local_offset.to_le_bytes());
    out.extend_from_slice(name);

    let cd_size = (out.len() as u32) - cd_offset;
    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[test]
fn stress_rejects_zip_slip_corrupt_empty_and_preserves_unicode_and_cancel_cleanup() {
    use mithrilzip::batch::{extract_archive, extract_pair};

    let engine = engine();
    let stop = AtomicBool::new(false);
    let work = temporary(None).unwrap();

    // 1. Zip Slip & drive-prefix traversal archives must never write outside extraction root.
    let outside = work.path().join("escaped.txt");
    for malicious_name in [
        b"../escaped.txt".as_slice(),
        b"../../escaped.txt".as_slice(),
        b"C:escaped.txt".as_slice(),
    ] {
        let evil = work.path().join("evil.zip");
        fs::write(
            &evil,
            build_stored_zip_with_entry_name(malicious_name, b"pwn"),
        )
        .unwrap();
        let stage = work.path().join("safe-out");
        let _ = fs::remove_dir_all(&stage);
        let res = engine
            .open(&evil, None, &stop)
            .and_then(|archive| engine.extract(&archive, &stage, None, None, &stop));
        assert!(res.is_err(), "traversal name {malicious_name:?} must fail");
        assert!(!outside.exists(), "traversal wrote outside destination");
    }

    // 2. Empty (0-byte) and truncated archives fail cleanly.
    let zero = work.path().join("zero.zip");
    fs::write(&zero, b"").unwrap();
    assert!(engine.open(&zero, None, &stop).is_err());

    let trunc = work.path().join("truncated.7z");
    fs::write(&trunc, b"7z\xbc\xaf\x27\x1c\x00\x04bad").unwrap();
    assert!(engine.open(&trunc, None, &stop).is_err());

    // 3. Heavy Unicode, emojis, accents, spaces, and empty files round-trip cleanly.
    let uni_dir = work.path().join("Relatório 🚀 [Final]");
    fs::create_dir_all(&uni_dir).unwrap();
    let uni_file = uni_dir.join("ação_ç_á_日本語.txt");
    let empty_file = uni_dir.join("vazio.txt");
    fs::write(&uni_file, "Conteúdo UTF-8 — 🔒").unwrap();
    fs::write(&empty_file, b"").unwrap();
    let uni_7z = work.path().join("pacote_ações.7z");
    engine
        .create(
            &uni_7z,
            std::slice::from_ref(&uni_dir),
            CreateOptions {
                format: FORMATS[1],
                level: 3,
                password: None,
                headers: false,
            },
            &stop,
        )
        .unwrap();
    let opened = engine.open(&uni_7z, None, &stop).unwrap();
    let out_uni = temporary(None).unwrap();
    engine
        .extract(&opened, out_uni.path(), None, None, &stop)
        .unwrap();
    assert_eq!(
        fs::read_to_string(
            out_uni
                .path()
                .join("Relatório 🚀 [Final]/ação_ç_á_日本語.txt")
        )
        .unwrap(),
        "Conteúdo UTF-8 — 🔒"
    );
    assert_eq!(
        fs::read(out_uni.path().join("Relatório 🚀 [Final]/vazio.txt")).unwrap(),
        b""
    );

    // 4. Mid-extraction cancel leaves clean state and no destination published.
    let pre_canceled = AtomicBool::new(true);
    let cancel_dest = work.path().join("cancel-out");
    let err = extract_archive(&engine, &uni_7z, &cancel_dest, None, &pre_canceled).unwrap_err();
    assert!(err.canceled);
    assert!(!cancel_dest.exists());

    // 5. Parallel batch stress test across 12 archives under Background profile budget.
    let perf = Controller::new(Profile::Background);
    let batch_engine = engine.with_performance(perf.clone());
    let sample = work.path().join("payload.txt");
    fs::write(&sample, "stress-batch-payload").unwrap();
    let mut archives = Vec::new();
    for i in 0..12 {
        let p = work.path().join(format!("item-{i:02}.zip"));
        batch_engine
            .create(
                &p,
                std::slice::from_ref(&sample),
                CreateOptions {
                    format: FORMATS[0],
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        archives.push(p);
    }
    let batch_dest = work.path().join("batch-12");
    fs::create_dir_all(&batch_dest).unwrap();
    for pair in archives.as_chunks::<2>().0 {
        let [a, b] = extract_pair(
            &batch_engine,
            [&pair[0], &pair[1]],
            &batch_dest,
            &perf,
            &stop,
        );
        for res in [a, b] {
            let extracted = res.unwrap().destination;
            assert_eq!(
                fs::read_to_string(extracted.join("payload.txt")).unwrap(),
                "stress-batch-payload"
            );
        }
    }
    assert_eq!(fs::read_dir(&batch_dest).unwrap().count(), 12);
}
