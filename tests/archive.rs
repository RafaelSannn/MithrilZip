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

#[test]
#[ignore = "stress"]
fn stress_five_thousand_nested_entries() {
    use std::time::Instant;

    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let root = work.path().join("pack");
    let total_files = 5_200usize;
    let t_gen = Instant::now();
    for dir_idx in 0..52usize {
        let sub = root
            .join(format!("dir_{dir_idx:02}"))
            .join(format!("nested_{:02}", dir_idx % 7));
        fs::create_dir_all(&sub).unwrap();
        for file_idx in 0..100usize {
            let global = dir_idx * 100 + file_idx;
            fs::write(
                sub.join(format!("entry_{global:04}.txt")),
                format!("payload-{global}\n"),
            )
            .unwrap();
        }
    }
    let gen_elapsed = t_gen.elapsed();

    let zip = work.path().join("stress_5200.zip");
    let t_create = Instant::now();
    engine
        .create(
            &zip,
            std::slice::from_ref(&root),
            CreateOptions {
                format: FORMATS[0],
                level: 1,
                password: None,
                headers: false,
            },
            &stop,
        )
        .unwrap();
    let create_elapsed = t_create.elapsed();

    let t_open = Instant::now();
    let opened = engine.open(&zip, None, &stop).unwrap();
    let open_elapsed = t_open.elapsed();
    assert_eq!(opened.file_count, total_files);
    assert!(opened.entries.len() > total_files);

    let t_search = Instant::now();
    let found = opened.filter_entries("", "entry_5199.txt");
    assert_eq!(found.len(), 1);
    assert!(opened.entries[found[0]].path.ends_with("entry_5199.txt"));

    let mut top = opened.filter_entries("pack", "");
    assert_eq!(top.len(), 52);
    top.sort_by_cached_key(|id| {
        let e = &opened.entries[*id];
        (!e.directory, e.name().to_lowercase())
    });
    assert_eq!(opened.entries[top[0]].name(), "dir_00");
    assert_eq!(opened.entries[top[51]].name(), "dir_51");
    let search_elapsed = t_search.elapsed();

    eprintln!(
        "[stress_5200] files={} entries={} gen={:?} create={:?} open={:?} search+sort={:?}",
        opened.file_count,
        opened.entries.len(),
        gen_elapsed,
        create_elapsed,
        open_elapsed,
        search_elapsed
    );
}

#[test]
#[ignore = "stress"]
fn stress_real_inflight_cancellation_kills_child_and_cleans_staging() {
    use mithrilzip::archive::PROGRESS_UNKNOWN;
    use mithrilzip::batch::extract_archive_to;
    use std::sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    };
    use std::time::{Duration, Instant};

    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let setup_stop = AtomicBool::new(false);

    // Build a 48 MiB pseudo-random payload so 7z LZMA decompression runs long enough
    // for us to cancel genuinely mid-flight while the child process is active.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut data = vec![0u8; 48 * 1024 * 1024];
    for chunk in data.as_chunks_mut::<8>().0 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *chunk = state.to_le_bytes();
    }
    let payload_dir = work.path().join("heavy");
    fs::create_dir_all(&payload_dir).unwrap();
    fs::write(payload_dir.join("blob.bin"), &data).unwrap();
    drop(data);

    let archive_path = work.path().join("heavy.7z");
    engine
        .create(
            &archive_path,
            std::slice::from_ref(&payload_dir),
            CreateOptions {
                format: FORMATS[1],
                level: 1,
                password: None,
                headers: false,
            },
            &setup_stop,
        )
        .unwrap();

    let dest_root = work.path().join("dest");
    fs::create_dir_all(&dest_root).unwrap();
    let target_folder = dest_root.join("heavy");

    let cancel = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU8::new(PROGRESS_UNKNOWN));
    let cancel_trigger = cancel.clone();
    let dest_watch = dest_root.clone();
    let progress_watch = progress.clone();

    let trigger_thread = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let staged = fs::read_dir(&dest_watch)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("mithrilzip-")
                });
            let started = progress_watch.load(Ordering::Relaxed) != PROGRESS_UNKNOWN;
            if staged || started {
                // Give 7z a brief moment to be actively decompressing before aborting.
                std::thread::sleep(Duration::from_millis(25));
                let fired_at = Instant::now();
                cancel_trigger.store(true, Ordering::Relaxed);
                return Some(fired_at);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        cancel_trigger.store(true, Ordering::Relaxed);
        None
    });

    let run_engine = engine.with_extract_progress(progress);
    let outcome = extract_archive_to(
        &run_engine,
        &archive_path,
        &target_folder,
        false,
        None,
        &cancel,
    );
    let cancel_fired = trigger_thread.join().unwrap();

    let err = outcome.expect_err("in-flight extraction should have been canceled");
    assert!(err.canceled, "expected canceled error, got: {err}");
    if let Some(fired_at) = cancel_fired {
        let abort_latency = fired_at.elapsed();
        assert!(
            abort_latency < Duration::from_secs(2),
            "cancellation took too long: {abort_latency:?}"
        );
        eprintln!("[stress_cancel] in-flight abort latency={abort_latency:?}");
    }

    // (a) Verify zero lingering or zombie 7z/7zz child processes on Linux.
    #[cfg(target_os = "linux")]
    {
        let my_pid = std::process::id().to_string();
        let mut children = Vec::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                if let Ok(status) = fs::read_to_string(entry.path().join("status")) {
                    let ppid = status
                        .lines()
                        .find_map(|l| l.strip_prefix("PPid:\t"))
                        .map(str::trim);
                    let comm = status
                        .lines()
                        .find_map(|l| l.strip_prefix("Name:\t"))
                        .map(str::trim);
                    if ppid == Some(my_pid.as_str()) && matches!(comm, Some("7z" | "7zz")) {
                        children.push(format!("{:?} (pid={})", comm, name.to_string_lossy()));
                    }
                }
            }
        }
        assert!(
            children.is_empty(),
            "Found lingering/zombie 7-Zip child processes: {children:?}"
        );
    }

    // (b) Verify zero leftover mithrilzip-* staging directories.
    let leftovers: Vec<String> = fs::read_dir(&dest_root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        leftovers.is_empty(),
        "Expected clean destination root with zero staging/partial files, found: {leftovers:?}"
    );
    // (c) Verify destination folder was never published.
    assert!(!target_folder.exists());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "stress"]
fn stress_linux_appimage_spaces_and_installer_idempotency() {
    use std::process::Command;

    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("dist");
    let appimage = fs::read_dir(&dist)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "AppImage"));
    let tarball = fs::read_dir(&dist)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with("-linux-x64.tar.gz"));

    let (Some(appimage), Some(tarball)) = (appimage, tarball) else {
        panic!(
            "Run ./scripts/package-linux.sh before executing stress_linux_appimage_spaces_and_installer_idempotency"
        );
    };

    let work = temporary(None).unwrap();
    let spaced_dir = work.path().join("teste mithril 0.8 áé");
    let out_dir = work.path().join("out spaced");
    let src_dir = work.path().join("src");
    fs::create_dir_all(&spaced_dir).unwrap();
    fs::create_dir_all(&out_dir).unwrap();
    fs::create_dir_all(&src_dir).unwrap();

    let copied_appimage = spaced_dir.join("MithrilZip.AppImage");
    fs::copy(&appimage, &copied_appimage).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&copied_appimage, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let engine = Engine::discover().unwrap();
    let sample = src_dir.join("nota.txt");
    fs::write(&sample, b"ok-spaced-appimage").unwrap();
    let sample_zip = work.path().join("Pacote Teste.zip");
    engine
        .create(
            &sample_zip,
            std::slice::from_ref(&sample),
            CreateOptions {
                format: FORMATS[0],
                level: 1,
                password: None,
                headers: false,
            },
            &AtomicBool::new(false),
        )
        .unwrap();

    let status = Command::new(&copied_appimage)
        .env_remove("MITHRILZIP_7ZIP")
        .args(["--appimage-extract-and-run", "--batch-cli", "--dest"])
        .arg(&out_dir)
        .args(["--threads", "2", "--"])
        .arg(&sample_zip)
        .status()
        .expect("spawn AppImage from spaced/accented path");
    assert!(status.success(), "AppImage --batch-cli failed: {status}");
    assert_eq!(
        fs::read_to_string(out_dir.join("Pacote Teste/nota.txt")).unwrap(),
        "ok-spaced-appimage"
    );

    // Extract tarball and verify install.sh idempotency (2x) + clean uninstall.sh.
    let untar_dir = work.path().join("portable");
    fs::create_dir_all(&untar_dir).unwrap();
    let tar_ok = Command::new("tar")
        .args(["-xzf"])
        .arg(&tarball)
        .arg("-C")
        .arg(&untar_dir)
        .status()
        .unwrap();
    assert!(tar_ok.success());
    let pkg_dir = fs::read_dir(&untar_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .expect("extracted package folder");

    let fake_home = work.path().join("fake-home");
    let xdg_data = fake_home.join(".local/share");
    fs::create_dir_all(&fake_home).unwrap();
    for pass in 1..=2 {
        let st = Command::new(pkg_dir.join("install.sh"))
            .arg("--dolphin")
            .env("HOME", &fake_home)
            .env("XDG_DATA_HOME", &xdg_data)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .status()
            .unwrap();
        assert!(st.success(), "install.sh pass {pass} failed");
    }
    assert!(fake_home.join(".local/lib/mithrilzip/mithrilzip").is_file());
    assert!(fake_home.join(".local/bin/mithrilzip").is_symlink());
    assert!(xdg_data.join("applications/mithrilzip.desktop").is_file());
    assert!(
        xdg_data
            .join("kio/servicemenus/mithrilzip-dolphin.desktop")
            .is_file()
    );

    let un_st = Command::new(pkg_dir.join("uninstall.sh"))
        .env("HOME", &fake_home)
        .env("XDG_DATA_HOME", &xdg_data)
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .status()
        .unwrap();
    assert!(un_st.success(), "uninstall.sh failed");
    assert!(!fake_home.join(".local/bin/mithrilzip").exists());
    assert!(!fake_home.join(".local/lib/mithrilzip").exists());
    assert!(!xdg_data.join("applications/mithrilzip.desktop").exists());
    assert!(!xdg_data.join("mime/packages/mithrilzip.xml").exists());
    assert!(
        !xdg_data
            .join("kio/servicemenus/mithrilzip-dolphin.desktop")
            .exists()
    );
    assert!(
        !xdg_data
            .join("kio/servicemenus/mithrilzip-dolphin-compress.desktop")
            .exists()
    );
    eprintln!(
        "[stress_linux_pkg] AppImage={} ({} B) spaced+accents & install(2x)+uninstall OK",
        appimage.display(),
        fs::metadata(&appimage).unwrap().len()
    );
}

#[test]
fn streaming_preview_enforces_hard_byte_cap_and_kills_child_without_hanging() {
    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // Highly compressible 4 MiB payload (zip-bomb-like expansion ratio) capped at 64 KiB.
    let payload: Vec<u8> = b"MithrilZip-Preview-Line-0123456789\n"
        .iter()
        .copied()
        .cycle()
        .take(4 * 1024 * 1024)
        .collect();
    let src = work.path().join("huge.log");
    fs::write(&src, &payload).unwrap();

    const CAP: usize = 64 * 1024;
    for format in [FORMATS[0], FORMATS[1]] {
        let arc_path = work.path().join(format!("bomb.{}", format.kind));
        engine
            .create(
                &arc_path,
                std::slice::from_ref(&src),
                CreateOptions {
                    format,
                    level: 5,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();
        let opened = engine.open(&arc_path, None, &stop).unwrap();
        let id = opened
            .entries
            .iter()
            .position(|e| e.name() == "huge.log")
            .unwrap();
        assert_eq!(opened.entries[id].size, Some(4 * 1024 * 1024));
        if format.kind == "zip" {
            assert!(opened.entries[id].packed_size.is_some());
        }

        let started = std::time::Instant::now();
        let streamed = engine
            .read_entry_bytes(&opened, id, None, CAP, &stop)
            .unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "Bounded preview stream took too long on {}",
            format.kind
        );
        assert!(streamed.truncated, "Expected truncation on {}", format.kind);
        assert_eq!(streamed.data.len(), CAP);
        assert_eq!(streamed.data.as_slice(), &payload[..CAP]);

        // Confirm zero lingering file handles or child locks after early kill + reap.
        fs::remove_file(&arc_path).unwrap();
        assert!(!arc_path.exists());
    }
}

#[test]
fn streaming_preview_respects_password_protection_and_cancellation() {
    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let dir = work.path().join("vault");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("secret.txt"), b"top-secret-preview").unwrap();

    let zip = work.path().join("vault.zip");
    engine
        .create(
            &zip,
            std::slice::from_ref(&dir),
            CreateOptions {
                format: FORMATS[0],
                level: 1,
                password: Some("mithril42"),
                headers: false,
            },
            &stop,
        )
        .unwrap();
    let opened = engine.open(&zip, None, &stop).unwrap();
    let file_id = opened
        .entries
        .iter()
        .position(|e| e.name() == "secret.txt")
        .unwrap();
    let dir_id = opened.entries.iter().position(|e| e.directory).unwrap();

    // Missing password returns needs_password immediately without hanging stdin.
    let err = engine
        .read_entry_bytes(&opened, file_id, None, 4096, &stop)
        .unwrap_err();
    assert!(err.needs_password);

    // Wrong password returns needs_password.
    let err = engine
        .read_entry_bytes(&opened, file_id, Some("wrong"), 4096, &stop)
        .unwrap_err();
    assert!(err.needs_password);

    // Correct session password streams exact bytes.
    let ok = engine
        .read_entry_bytes(&opened, file_id, Some("mithril42"), 4096, &stop)
        .unwrap();
    assert!(!ok.truncated);
    assert_eq!(ok.data, b"top-secret-preview");

    // Pre-canceled flag aborts immediately.
    let canceled = AtomicBool::new(true);
    let err = engine
        .read_entry_bytes(&opened, file_id, Some("mithril42"), 4096, &canceled)
        .unwrap_err();
    assert!(err.canceled);

    // Directory cannot be streamed as preview bytes.
    assert!(
        engine
            .read_entry_bytes(&opened, dir_id, Some("mithril42"), 4096, &stop)
            .is_err()
    );
}

#[test]
fn write_capabilities_distinguishes_editable_from_readonly_and_multivolume() {
    use mithrilzip::archive::{ReadOnlyReason, archive_write_capabilities};
    use std::path::Path;

    for editable in [
        "mod.zip",
        "PACK.7Z",
        "backup.tar",
        "image.wim",
        "/tmp/dir with spaces/game.zip",
    ] {
        let caps = archive_write_capabilities(Path::new(editable));
        assert!(caps.editable, "{editable} should be editable");
        assert!(caps.reason.is_none());
    }

    for multi in [
        "TLOZ.part1.rar",
        "TLOZ.PART02.RAR",
        "split.7z.001",
        "split.zip.002",
        "old.z01",
        "old.r00",
    ] {
        let caps = archive_write_capabilities(Path::new(multi));
        assert!(!caps.editable, "{multi} must be read-only");
        assert_eq!(caps.reason, Some(ReadOnlyReason::MultiVolume));
    }

    for tar_comp in ["src.tar.gz", "src.tgz", "src.tar.xz", "src.tar.zst"] {
        let caps = archive_write_capabilities(Path::new(tar_comp));
        assert!(!caps.editable, "{tar_comp} must be read-only");
        assert_eq!(caps.reason, Some(ReadOnlyReason::CompressedTar));
    }

    for readonly in [
        "archive.rar",
        "disc.iso",
        "setup.cab",
        "pkg.rpm",
        "pkg.deb",
        "app.dmg",
    ] {
        let caps = archive_write_capabilities(Path::new(readonly));
        assert!(!caps.editable, "{readonly} must be read-only");
        assert!(matches!(
            caps.reason,
            Some(ReadOnlyReason::UnsupportedFormat(_))
        ));
    }
}

#[test]
fn in_archive_mutations_add_subfolder_rename_move_copy_and_delete_in_zip_and_7z() {
    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let root = work.path().join("game");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("ch0.txt"), b"chapter zero").unwrap();
    let extra_dir = work.path().join("incoming");
    fs::create_dir_all(&extra_dir).unwrap();
    let extra_file = extra_dir.join("patch.txt");
    fs::write(&extra_file, b"patch payload").unwrap();

    for format in [FORMATS[0], FORMATS[1]] {
        let arc_path = work.path().join(format!("mutate.{}", format.kind));
        engine
            .create(
                &arc_path,
                std::slice::from_ref(&root),
                CreateOptions {
                    format,
                    level: 1,
                    password: None,
                    headers: false,
                },
                &stop,
            )
            .unwrap();

        // 1. Add file inside subfolder `game/patches`.
        let opened = engine.open(&arc_path, None, &stop).unwrap();
        assert!(opened.editable);
        assert!(opened.comment.is_none());
        engine
            .add_in_folder(
                &opened,
                std::slice::from_ref(&extra_file),
                "game/patches",
                None,
                &stop,
            )
            .unwrap();

        let opened = engine.open(&arc_path, None, &stop).unwrap();
        let patch_id = opened
            .entries
            .iter()
            .position(|e| e.path == "game/patches/patch.txt")
            .expect("patch.txt added in subfolder");
        assert!(!opened.entries[patch_id].method.is_empty());
        assert!(!opened.entries[patch_id].crc.is_empty());

        // 2. Rename `game/patches/patch.txt` -> `game/patches/hotfix.txt`.
        engine
            .rename(&opened, patch_id, "hotfix.txt", None, &stop)
            .unwrap();
        let opened = engine.open(&arc_path, None, &stop).unwrap();
        let hotfix_id = opened
            .entries
            .iter()
            .position(|e| e.path == "game/patches/hotfix.txt")
            .expect("hotfix.txt renamed");
        assert!(
            opened
                .entries
                .iter()
                .all(|e| e.path != "game/patches/patch.txt")
        );

        // 3. Copy + Paste internal (`game/patches/hotfix.txt` into `game`).
        engine
            .copy_entries(&opened, &[hotfix_id], "game", None, &stop)
            .unwrap();
        let opened = engine.open(&arc_path, None, &stop).unwrap();
        assert!(opened.entries.iter().any(|e| e.path == "game/hotfix.txt"));
        assert!(
            opened
                .entries
                .iter()
                .any(|e| e.path == "game/patches/hotfix.txt")
        );

        // 4. Cut + Paste internal (move `game/hotfix.txt` into archive root `""`).
        let copy_id = opened
            .entries
            .iter()
            .position(|e| e.path == "game/hotfix.txt")
            .unwrap();
        engine
            .move_entries(&opened, &[copy_id], "", None, &stop)
            .unwrap();
        let opened = engine.open(&arc_path, None, &stop).unwrap();
        let root_hotfix = opened
            .entries
            .iter()
            .position(|e| e.path == "hotfix.txt")
            .expect("hotfix.txt moved to root");
        assert!(opened.entries.iter().all(|e| e.path != "game/hotfix.txt"));

        // 5. Delete `hotfix.txt` at root.
        engine.delete(&opened, &[root_hotfix], None, &stop).unwrap();
        let final_arc = engine.open(&arc_path, None, &stop).unwrap();
        assert!(final_arc.entries.iter().all(|e| e.path != "hotfix.txt"));
        assert!(final_arc.entries.iter().any(|e| e.path == "game/ch0.txt"));
        assert!(
            final_arc
                .entries
                .iter()
                .any(|e| e.path == "game/patches/hotfix.txt")
        );
        let (subfolders, files, total_size, _) = final_arc.folder_stats("game");
        assert_eq!(subfolders, 1);
        assert_eq!(files, 2);
        assert_eq!(
            total_size,
            (b"chapter zero".len() + b"patch payload".len()) as u64
        );
    }
}

#[test]
fn parses_archive_comment_when_present_and_none_when_empty() {
    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // Minimal valid ZIP with a single stored entry `a.txt` and an embedded EOCD comment.
    let make_zip_with_comment = |comment: &[u8]| -> Vec<u8> {
        let name = b"a.txt";
        let data = b"hi";
        let crc: u32 = 0xD893_2AAC; // CRC32("hi")
        let mut buf = Vec::new();
        // Local file header
        buf.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name);
        buf.extend_from_slice(data);
        let cd_offset = buf.len() as u32;
        // Central directory header
        buf.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(name);
        let cd_size = (buf.len() as u32) - cd_offset;
        // EOCD
        buf.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        buf.extend_from_slice(comment);
        buf
    };

    let with_comment = work.path().join("with_comment.zip");
    fs::write(
        &with_comment,
        make_zip_with_comment(b"Archive comment:\nLine 2 MithrilZip"),
    )
    .unwrap();
    let opened = engine.open(&with_comment, None, &stop).unwrap();
    assert_eq!(
        opened.comment.as_deref(),
        Some("Archive comment:\nLine 2 MithrilZip")
    );

    let no_comment = work.path().join("no_comment.zip");
    fs::write(&no_comment, make_zip_with_comment(b"")).unwrap();
    let opened_empty = engine.open(&no_comment, None, &stop).unwrap();
    assert!(opened_empty.comment.is_none());
}

#[test]
fn isolated_external_open_extracts_single_item_and_cleans_session_temp_on_drop() {
    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    let src = work.path().join("readme.txt");
    fs::write(&src, b"open externally").unwrap();
    let zip = work.path().join("ext.zip");
    engine
        .create(
            &zip,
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
    let opened = engine.open(&zip, None, &stop).unwrap();
    let id = opened
        .entries
        .iter()
        .position(|e| e.name() == "readme.txt")
        .unwrap();

    let session_dir = temporary(Some(work.path())).unwrap();
    let session_path = session_dir.path().to_path_buf();
    let paths = engine
        .extract(&opened, session_dir.path(), Some(&[id]), None, &stop)
        .unwrap();
    assert_eq!(paths.len(), 1);
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "open externally");

    // Dropping the session TempDir (when closing archive/app) removes the extracted temp copy.
    drop(session_dir);
    assert!(!session_path.exists());
}

#[test]
fn resolve_primary_volume_handles_all_secondary_patterns_present_and_missing() {
    use mithrilzip::archive::{VolumeResolution, resolve_primary_volume};

    let work = temporary(None).unwrap();
    let dir = work.path();

    // Missing primary volumes return MissingPrimary with expected volume 1 filename.
    for (secondary, expected) in [
        ("Game.part2.rar", "Game.part1.rar"),
        ("Game.part02.rar", "Game.part01.rar"),
        ("Game.part002.rar", "Game.part001.rar"),
        ("Pack.7z.002", "Pack.7z.001"),
        ("Old.r00", "Old.rar"),
        ("Split.z01", "Split.zip"),
    ] {
        let p = dir.join(secondary);
        fs::write(&p, b"part").unwrap();
        assert_eq!(
            resolve_primary_volume(&p),
            VolumeResolution::MissingPrimary {
                requested: p.clone(),
                expected_name: expected.to_owned(),
            },
            "expected missing volume 1 for {secondary}"
        );
    }

    // Existing primary volumes redirect cleanly (including part02 -> fallback part1).
    let p1 = dir.join("Game.part1.rar");
    fs::write(&p1, b"v1").unwrap();
    assert_eq!(
        resolve_primary_volume(&dir.join("Game.part2.rar")),
        VolumeResolution::Redirected {
            requested: dir.join("Game.part2.rar"),
            primary: p1.clone(),
        }
    );
    // part02 falls back to part1.rar when part01.rar does not exist.
    assert_eq!(
        resolve_primary_volume(&dir.join("Game.part02.rar")),
        VolumeResolution::Redirected {
            requested: dir.join("Game.part02.rar"),
            primary: p1.clone(),
        }
    );
    // When part01.rar DOES exist, part02 prefers part01.rar.
    let p01 = dir.join("Game.part01.rar");
    fs::write(&p01, b"v01").unwrap();
    assert_eq!(
        resolve_primary_volume(&dir.join("Game.part02.rar")),
        VolumeResolution::Redirected {
            requested: dir.join("Game.part02.rar"),
            primary: p01.clone(),
        }
    );
    // part002 -> part001.rar
    let p001 = dir.join("Game.part001.rar");
    fs::write(&p001, b"v001").unwrap();
    assert_eq!(
        resolve_primary_volume(&dir.join("Game.part002.rar")),
        VolumeResolution::Redirected {
            requested: dir.join("Game.part002.rar"),
            primary: p001.clone(),
        }
    );
    // .7z.002 -> .7z.001, .r00 -> .rar, .z01 -> .zip
    for (secondary, primary_name) in [
        ("Pack.7z.002", "Pack.7z.001"),
        ("Old.r00", "Old.rar"),
        ("Split.z01", "Split.zip"),
    ] {
        let primary = dir.join(primary_name);
        fs::write(&primary, b"v1").unwrap();
        assert_eq!(
            resolve_primary_volume(&dir.join(secondary)),
            VolumeResolution::Redirected {
                requested: dir.join(secondary),
                primary: primary.clone(),
            }
        );
        // Primary volumes themselves stay Primary.
        assert_eq!(
            resolve_primary_volume(&primary),
            VolumeResolution::Primary(primary)
        );
    }

    // Volume 1 patterns and ordinary files stay Primary.
    assert_eq!(resolve_primary_volume(&p1), VolumeResolution::Primary(p1));
    let plain = dir.join("backup.2026");
    fs::write(&plain, b"not-a-volume").unwrap();
    assert_eq!(
        resolve_primary_volume(&plain),
        VolumeResolution::Primary(plain)
    );
}

#[test]
fn extract_7z_error_summary_strips_slt_blocks_and_never_truncates_mid_word() {
    use mithrilzip::archive::extract_7z_error_summary;

    let raw_slt_stdout = "\
7-Zip (z) 26.00 (x64) : Copyright (c) 1999-2026 Igor Pavlov : 2026-02-12
 64-bit locale=C.UTF-8 Threads:16 OPEN_MAX:1024, ASM

Scanning the drive for archives:
1 file, 1048576 bytes (1024 KiB)

Listing archive: /tmp/Archive.part2.rar

--
Path = /tmp/Archive.part2.rar
Type = Rar5
ERRORS:
Headers Error
Physical Size = 1048576
Total Physical Size = 1048576
Characteristics = Volume

----------
Path = payload/data.bin
Size = 2048000
Packed Size = 1048576
Modified = 2026-12-14 04:00:00
Attributes = A
CRC = 
Encrypted = -
Method = m0
Block = 0
Split Before = +
Split After = +
Volume Index = 1
Characteristics = Volume
";

    let summary = extract_7z_error_summary(raw_slt_stdout, "");
    assert!(
        summary.contains("Headers Error"),
        "expected 'Headers Error' in summary, got: {summary:?}"
    );
    for forbidden in [
        "Split Before",
        "Volume Index",
        "Encrypted =",
        "Characteristics",
        "Path =",
        "Physical Size",
    ] {
        assert!(
            !summary.contains(forbidden),
            "summary must not leak `-slt` metadata {forbidden:?}, got: {summary:?}"
        );
    }

    // Verify oversized single error line truncates on word boundary (never mid-word).
    let long_stderr = format!("ERROR: {}", "longword ".repeat(120));
    let truncated = extract_7z_error_summary("", &long_stderr);
    assert!(truncated.ends_with('…'));
    assert!(truncated.chars().count() <= 600);
    assert!(
        truncated.ends_with("longword…"),
        "truncation must land on a whole word boundary, got tail: {:?}",
        &truncated[truncated.len().saturating_sub(24)..]
    );
}

#[test]
fn opening_secondary_7z_volume_redirects_to_volume_one_and_reports_missing_primary() {
    use mithrilzip::archive::{CreateSettings, ErrorKind};

    let engine = Engine::discover().expect("7-Zip engine must be available");
    let work = temporary(None).unwrap();
    let stop = AtomicBool::new(false);

    // Deterministic incompressible payload so `-v24k` splits cleanly into `.7z.001` + `.7z.002`+.
    let mut bytes = Vec::with_capacity(64 * 1024);
    let mut state: u32 = 0x1234_5678;
    for _ in 0..(64 * 1024) {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        bytes.push((state >> 24) as u8);
    }
    let payload_file = work.path().join("blob.bin");
    fs::write(&payload_file, &bytes).unwrap();

    let target = work.path().join("split.7z");
    let first_volume = engine
        .create_with_settings(
            &target,
            std::slice::from_ref(&payload_file),
            CreateOptions {
                format: FORMATS[1], // 7z
                level: 0,           // store for predictable split size
                password: None,
                headers: false,
            },
            CreateSettings {
                verify: false,
                solid: Some(false),
                volume_bytes: Some(24 * 1024),
            },
            &stop,
        )
        .unwrap();

    let vol1 = first_volume;
    let vol2 = vol1.with_file_name("split.7z.002");
    assert!(vol1.is_file(), "expected .7z.001 at {}", vol1.display());
    assert!(vol2.is_file(), "expected .7z.002 at {}", vol2.display());

    // Opening `.7z.002` automatically redirects to `.7z.001` and lists/extracts cleanly.
    let opened = engine.open(&vol2, None, &stop).unwrap();
    assert_eq!(opened.path, vol1);
    assert_eq!(opened.redirected_from.as_deref(), Some(vol2.as_path()));
    assert!(opened.entries.iter().any(|e| e.name() == "blob.bin"));

    let out_dir = temporary(Some(work.path())).unwrap();
    let extracted = engine
        .extract(&opened, out_dir.path(), None, None, &stop)
        .unwrap();
    assert_eq!(extracted.len(), 1);
    assert_eq!(fs::read(&extracted[0]).unwrap(), bytes);

    // Removing `.7z.001` and opening `.7z.002` returns MissingPrimaryVolume without 7z Headers Error.
    fs::remove_file(&vol1).unwrap();
    let err = engine.open(&vol2, None, &stop).unwrap_err();
    assert_eq!(
        err.kind,
        ErrorKind::MissingPrimaryVolume {
            expected_name: "split.7z.001".to_owned(),
        }
    );
}
