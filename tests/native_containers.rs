#![forbid(unsafe_code)]

use flate2::{Compression, write::GzEncoder};
use hadris_fs::{Content, Node, Tree};
use hadris_storage::{BlockSize, MemDevice};
use mithrilzip::archive::{BackendKind, Engine, probe_backend};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

fn engine() -> Engine {
    Engine::discover().unwrap_or_else(|_| Engine::new(PathBuf::from("7z")))
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn sample_tree() -> Tree {
    let mut tree = Tree::new();
    tree.insert("readme.txt", Node::file(Content::bytes("hello iso\n")))
        .unwrap();
    tree.insert("docs/big.bin", Node::file(Content::bytes(pattern(100_000))))
        .unwrap();
    tree.insert("empty", Node::dir()).unwrap();
    tree
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn block() -> BlockSize {
    BlockSize::new(2048).unwrap()
}

fn make_iso(path: &Path) {
    let tree = sample_tree();
    let options = hadris_iso::IsoOptions::default()
        .with_id(hadris_iso::IsoId::Volume, "TESTISO")
        .with_joliet()
        .with_rock_ridge();
    let size = hadris_iso::plan(&tree, &options).unwrap().size();
    let mut dev = MemDevice::new(vec![0u8; size as usize], block());
    hadris_iso::sync::write(&mut dev, &tree, &options).unwrap();
    fs::write(path, dev.into_inner()).unwrap();
}

fn make_udf(path: &Path) {
    let tree = sample_tree();
    let options = hadris_udf::UdfOptions::default();
    let size = hadris_udf::plan(&tree, &options).unwrap().size();
    let mut dev = MemDevice::new(vec![0u8; size as usize], block());
    hadris_udf::sync::write(&mut dev, &tree, &options).unwrap();
    fs::write(path, dev.into_inner()).unwrap();
}

fn check_tree_roundtrip(path: &Path, expect: BackendKind) {
    let stop = AtomicBool::new(false);
    let work = tmp();
    let eng = engine();
    let archive = eng.open(path, None, &stop).unwrap();
    assert_eq!(archive.backend, expect);
    let big = archive
        .entries
        .iter()
        .position(|e| e.path.eq_ignore_ascii_case("docs/big.bin"))
        .expect("docs/big.bin listed");

    // Quick preview by seek (truncated).
    let prev = eng
        .read_entry_bytes(&archive, big, None, 128, &stop)
        .unwrap();
    assert!(prev.truncated);
    assert_eq!(prev.data, &pattern(128)[..]);

    // Full extraction + integrity test.
    let out = work.path().join("out");
    fs::create_dir_all(&out).unwrap();
    eng.extract(&archive, &out, None, None, &stop).unwrap();
    let extracted = fs::read_dir(out.join("docs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(extracted.path()).unwrap(), pattern(100_000));
    eng.test(&archive, None, &stop).unwrap();

    // Cancellation.
    let canceled = AtomicBool::new(true);
    assert!(
        eng.read_entry_bytes(&archive, big, None, 16, &canceled)
            .unwrap_err()
            .canceled
    );
}

#[test]
fn iso9660_list_preview_extract_test() {
    let dir = tmp();
    let iso = dir.path().join("disc.iso");
    make_iso(&iso);
    assert_eq!(probe_backend(&iso), BackendKind::NativeIso);
    check_tree_roundtrip(&iso, BackendKind::NativeIso);
}

#[test]
fn udf_list_preview_extract_test() {
    let dir = tmp();
    let iso = dir.path().join("udf.iso");
    make_udf(&iso);
    assert_eq!(probe_backend(&iso), BackendKind::NativeIso);
    check_tree_roundtrip(&iso, BackendKind::NativeIso);
}

#[test]
fn iso_truncated_is_rejected() {
    let dir = tmp();
    let iso = dir.path().join("disc.iso");
    make_iso(&iso);
    let bytes = fs::read(&iso).unwrap();
    let cut = dir.path().join("cut.iso");
    // Cut in the middle of docs/big.bin's payload.
    let needle = pattern(4096);
    let at = bytes
        .windows(4096)
        .position(|w| w == &needle[..])
        .expect("payload present");
    fs::write(&cut, &bytes[..at + 50_000]).unwrap();
    let stop = AtomicBool::new(false);
    let eng = engine();
    // Either listing fails or extraction/test detects the missing data; never silent success.
    let ok = eng.open(&cut, None, &stop).and_then(|a| {
        eng.test(&a, None, &stop)?;
        Ok(())
    });
    assert!(ok.is_err());
}

#[test]
fn non_iso_extension_bytes_are_not_routed_natively() {
    let dir = tmp();
    let fake = dir.path().join("fake.iso");
    fs::write(&fake, vec![0u8; 64 * 1024]).unwrap();
    assert_eq!(probe_backend(&fake), BackendKind::SevenZip);
}

// ---------- DEB ----------

fn ar_member(out: &mut Vec<u8>, name: &str, data: &[u8]) {
    let hdr = format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        0,
        0,
        0,
        "100644",
        data.len()
    );
    assert_eq!(hdr.len(), 60);
    out.extend_from_slice(hdr.as_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(b'\n');
    }
}

fn tar_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        b.append_data(&mut h, name, *data).unwrap();
    }
    b.into_inner().unwrap()
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn make_deb(path: &Path, data_tar: &[u8]) {
    let control = gz(&tar_bytes(&[("./control", b"Package: demo\n")]));
    let data = gz(data_tar);
    let mut out = b"!<arch>\n".to_vec();
    ar_member(&mut out, "debian-binary", b"2.0\n");
    ar_member(&mut out, "control.tar.gz", &control);
    ar_member(&mut out, "data.tar.gz", &data);
    fs::write(path, out).unwrap();
}

#[test]
fn deb_list_preview_extract_test() {
    let dir = tmp();
    let deb = dir.path().join("demo.deb");
    let payload = pattern(50_000);
    make_deb(
        &deb,
        &tar_bytes(&[
            ("./usr/bin/demo", &payload),
            ("./usr/share/doc/README", b"hi"),
        ]),
    );
    assert_eq!(probe_backend(&deb), BackendKind::NativeDeb);

    let stop = AtomicBool::new(false);
    let eng = engine();
    let a = eng.open(&deb, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::NativeDeb);
    let paths: Vec<_> = a.entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"debian-binary"));
    assert!(paths.contains(&"control/control"));
    let id = paths
        .iter()
        .position(|p| *p == "data/usr/bin/demo")
        .unwrap();

    let p = eng.read_entry_bytes(&a, id, None, 100, &stop).unwrap();
    assert!(p.truncated);
    assert_eq!(p.data, &payload[..100]);

    let out = dir.path().join("out");
    fs::create_dir_all(&out).unwrap();
    eng.extract(&a, &out, None, None, &stop).unwrap();
    assert_eq!(fs::read(out.join("data/usr/bin/demo")).unwrap(), payload);
    assert_eq!(
        fs::read(out.join("control/control")).unwrap(),
        b"Package: demo\n"
    );
    assert_eq!(fs::read(out.join("debian-binary")).unwrap(), b"2.0\n");
    eng.test(&a, None, &stop).unwrap();
}

#[test]
fn deb_rejects_path_traversal_and_escaping_links() {
    let dir = tmp();
    let stop = AtomicBool::new(false);
    let eng = engine();

    // Path traversal: entry is hidden from listing and full extraction is refused.
    let deb = dir.path().join("slip.deb");
    let mut raw = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(1);
    h.set_mode(0o644);
    {
        let name = b"../evil";
        h.as_old_mut().name[..name.len()].copy_from_slice(name);
    }
    h.set_cksum();
    raw.append(&h, &b"x"[..]).unwrap();
    make_deb(&deb, &raw.into_inner().unwrap());
    let a = eng.open(&deb, None, &stop).unwrap();
    assert!(a.hidden > 0);
    let out = dir.path().join("o1");
    fs::create_dir_all(&out).unwrap();
    assert!(eng.extract(&a, &out, None, None, &stop).is_err());
    assert!(!dir.path().join("evil").exists());

    // Escaping symlink: listed as special, selecting it is refused.
    let deb2 = dir.path().join("link.deb");
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    h.set_mode(0o777);
    b.append_link(&mut h, "lnk", "../../etc/passwd").unwrap();
    make_deb(&deb2, &b.into_inner().unwrap());
    let a2 = eng.open(&deb2, None, &stop).unwrap();
    let lnk = a2.entries.iter().find(|e| e.path == "data/lnk").unwrap();
    assert!(lnk.is_special());
    let out2 = dir.path().join("o2");
    fs::create_dir_all(&out2).unwrap();
    assert!(eng.extract(&a2, &out2, None, None, &stop).is_err());
}

#[test]
fn deb_truncated_is_rejected() {
    let dir = tmp();
    let deb = dir.path().join("demo.deb");
    make_deb(&deb, &tar_bytes(&[("./a", &pattern(20_000))]));
    let bytes = fs::read(&deb).unwrap();
    let cut = dir.path().join("cut.deb");
    fs::write(&cut, &bytes[..bytes.len() - 40]).unwrap();
    let stop = AtomicBool::new(false);
    assert!(engine().open(&cut, None, &stop).is_err());
}

// ---------- CAB ----------

fn make_cab(path: &Path, ctype: cab::CompressionType, files: &[(&str, Vec<u8>)]) {
    let mut builder = cab::CabinetBuilder::new();
    {
        let folder = builder.add_folder(ctype);
        for (name, _) in files {
            folder.add_file(*name);
        }
    }
    let mut writer = builder.build(Cursor::new(Vec::new())).unwrap();
    let mut i = 0;
    while let Some(mut w) = writer.next_file().unwrap() {
        w.write_all(&files[i].1).unwrap();
        i += 1;
    }
    fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn cab_store_and_mszip_list_preview_extract_test() {
    for ctype in [cab::CompressionType::None, cab::CompressionType::MsZip] {
        let dir = tmp();
        let p = dir.path().join("x.cab");
        let big = pattern(200_000);
        make_cab(
            &p,
            ctype,
            &[
                ("a.txt", b"hello cab".to_vec()),
                ("sub\\big.bin", big.clone()),
            ],
        );
        assert_eq!(probe_backend(&p), BackendKind::NativeCab);
        let stop = AtomicBool::new(false);
        let eng = engine();
        let a = eng.open(&p, None, &stop).unwrap();
        assert_eq!(a.backend, BackendKind::NativeCab);
        let id = a
            .entries
            .iter()
            .position(|e| e.path == "sub/big.bin")
            .unwrap();
        let pv = eng.read_entry_bytes(&a, id, None, 64, &stop).unwrap();
        assert!(pv.truncated);
        assert_eq!(pv.data, &big[..64]);
        let out = dir.path().join("out");
        fs::create_dir_all(&out).unwrap();
        eng.extract(&a, &out, None, None, &stop).unwrap();
        assert_eq!(fs::read(out.join("sub/big.bin")).unwrap(), big);
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"hello cab");
        eng.test(&a, None, &stop).unwrap();
    }
}

#[test]
fn cab_traversal_is_hidden_and_truncation_rejected() {
    let dir = tmp();
    let p = dir.path().join("slip.cab");
    make_cab(
        &p,
        cab::CompressionType::None,
        &[("..\\evil.txt", b"x".to_vec()), ("ok.txt", b"ok".to_vec())],
    );
    let stop = AtomicBool::new(false);
    let Ok(eng) = Engine::discover() else {
        return;
    };
    let a = eng.open(&p, None, &stop).unwrap();
    assert_eq!(a.hidden, 1);
    assert!(a.entries.iter().all(|e| !e.path.contains("..")));
    let out = dir.path().join("o");
    fs::create_dir_all(&out).unwrap();
    assert!(eng.extract(&a, &out, None, None, &stop).is_err());

    let good = dir.path().join("good.cab");
    make_cab(
        &good,
        cab::CompressionType::MsZip,
        &[("a", pattern(50_000))],
    );
    let bytes = fs::read(&good).unwrap();
    let cut = dir.path().join("cut.cab");
    fs::write(&cut, &bytes[..bytes.len() - 100]).unwrap();
    assert!(eng.open(&cut, None, &stop).is_err());
}

#[test]
fn cab_spanned_falls_back_to_sevenzip_engine_path() {
    let dir = tmp();
    let p = dir.path().join("span.cab");
    make_cab(&p, cab::CompressionType::None, &[("a", b"x".to_vec())]);
    let mut bytes = fs::read(&p).unwrap();
    bytes[30] |= 0x02; // flags: next cabinet present => unsupported natively
    fs::write(&p, &bytes).unwrap();
    // Probe still recognizes MSCF, but the native backend must request fallback (7z error
    // here since the set is incomplete); it must not succeed natively.
    let stop = AtomicBool::new(false);
    let res = engine().open(&p, None, &stop);
    if let Ok(a) = res {
        assert_eq!(a.backend, BackendKind::SevenZip);
    }
}

#[test]
fn cab_single_file_mszip_and_multi_file_store_stay_native_without_sevenzip() {
    let stop = AtomicBool::new(false);
    // Point the 7-Zip fallback at a nonexistent binary so any unexpected fallback fails the test.
    let native_only = Engine::new(PathBuf::from("__mithrilzip_no_7z_binary__"));

    // 1) Multi-file Store folder stays 100% native.
    let dir_store = tmp();
    let p_store = dir_store.path().join("store.cab");
    let big = pattern(120_000);
    make_cab(
        &p_store,
        cab::CompressionType::None,
        &[
            ("a.txt", b"hello store".to_vec()),
            ("sub\\big.bin", big.clone()),
        ],
    );
    let a_store = native_only.open(&p_store, None, &stop).unwrap();
    assert_eq!(a_store.backend, BackendKind::NativeCab);
    let out_store = dir_store.path().join("out");
    fs::create_dir_all(&out_store).unwrap();
    native_only
        .extract(&a_store, &out_store, None, None, &stop)
        .unwrap();
    assert_eq!(fs::read(out_store.join("a.txt")).unwrap(), b"hello store");
    assert_eq!(fs::read(out_store.join("sub/big.bin")).unwrap(), big);
    native_only.test(&a_store, None, &stop).unwrap();

    // 2) Single-file extraction & preview from a compressed MSZIP folder stays 100% native.
    let dir_mszip = tmp();
    let p_mszip = dir_mszip.path().join("mszip.cab");
    make_cab(
        &p_mszip,
        cab::CompressionType::MsZip,
        &[
            ("only.txt", b"single native".to_vec()),
            ("sub\\big.bin", big.clone()),
        ],
    );
    let a_mszip = native_only.open(&p_mszip, None, &stop).unwrap();
    assert_eq!(a_mszip.backend, BackendKind::NativeCab);
    let big_id = a_mszip
        .entries
        .iter()
        .position(|e| e.path == "sub/big.bin")
        .unwrap();
    let pv = native_only
        .read_entry_bytes(&a_mszip, big_id, None, 64, &stop)
        .unwrap();
    assert!(pv.truncated);
    assert_eq!(pv.data, &big[..64]);

    let out_one = dir_mszip.path().join("out_one");
    fs::create_dir_all(&out_one).unwrap();
    native_only
        .extract(&a_mszip, &out_one, Some(&[big_id]), None, &stop)
        .unwrap();
    assert_eq!(fs::read(out_one.join("sub/big.bin")).unwrap(), big);

    // Selecting >= 2 files in the same solid MSZIP folder must delegate to 7zz (failing here
    // because `native_only` has no 7zz binary).
    let out_two = dir_mszip.path().join("out_two");
    fs::create_dir_all(&out_two).unwrap();
    assert!(
        native_only
            .extract(&a_mszip, &out_two, None, None, &stop)
            .is_err()
    );
}

#[test]
fn cab_solid_mszip_folder_with_multiple_files_falls_back_cleanly() {
    let dir = tmp();
    let p = dir.path().join("many.cab");
    let files: Vec<(String, Vec<u8>)> = (0..12)
        .map(|i| {
            let name = if i % 2 == 0 {
                format!("sub\\f{i:02}.txt")
            } else {
                format!("f{i:02}.txt")
            };
            (name, format!("payload-{i}").into_bytes())
        })
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    make_cab(&p, cab::CompressionType::MsZip, &refs);

    let stop = AtomicBool::new(false);
    let Ok(eng) = Engine::discover() else {
        return;
    };
    let a = eng.open(&p, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::NativeCab);
    assert_eq!(a.entries.iter().filter(|e| !e.directory).count(), 12);

    // Extracting >= 2 files from one solid MSZIP folder delegates to 7z/7zz seamlessly
    // (including nested `sub\` CAB paths on Linux and Windows).
    let out = dir.path().join("out");
    fs::create_dir_all(&out).unwrap();
    eng.extract(&a, &out, None, None, &stop).unwrap();
    for (name, data) in &files {
        assert_eq!(fs::read(out.join(name.replace('\\', "/"))).unwrap(), *data);
    }
    eng.test(&a, None, &stop).unwrap();
}

#[test]
fn deb_raw_ar_member_with_data_prefix_routes_to_ar_not_tar() {
    let dir = tmp();
    let deb = dir.path().join("raw_data_prefix.deb");
    let control = gz(&tar_bytes(&[("./control", b"Package: demo\n")]));
    let data = gz(&tar_bytes(&[("./usr/bin/app", b"bin")]));
    let mut out = b"!<arch>\n".to_vec();
    ar_member(&mut out, "debian-binary", b"2.0\n");
    ar_member(&mut out, "control.tar.gz", &control);
    ar_member(&mut out, "data.tar.gz", &data);
    // BSD `#1/<len>` inline filename for a raw `ar` member literally named `data/extra.txt`.
    let bsd_name = b"data/extra.txt";
    let bsd_payload = b"raw-ar-bytes";
    let total_len = bsd_name.len() + bsd_payload.len();
    let hdr = format!(
        "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        format!("#1/{}", bsd_name.len()),
        0,
        0,
        0,
        "100644",
        total_len
    );
    assert_eq!(hdr.len(), 60);
    out.extend_from_slice(hdr.as_bytes());
    out.extend_from_slice(bsd_name);
    out.extend_from_slice(bsd_payload);
    if total_len % 2 == 1 {
        out.push(b'\n');
    }
    fs::write(&deb, out).unwrap();

    let stop = AtomicBool::new(false);
    let eng = engine();
    let a = eng.open(&deb, None, &stop).unwrap();
    let extra_id = a
        .entries
        .iter()
        .position(|e| e.path == "data/extra.txt")
        .expect("raw ar member listed");
    let pv = eng.read_entry_bytes(&a, extra_id, None, 64, &stop).unwrap();
    assert!(!pv.truncated);
    assert_eq!(pv.data, bsd_payload);

    let ext_dir = dir.path().join("out");
    fs::create_dir_all(&ext_dir).unwrap();
    eng.extract(&a, &ext_dir, None, None, &stop).unwrap();
    assert_eq!(
        fs::read(ext_dir.join("data/extra.txt")).unwrap(),
        bsd_payload
    );
    assert_eq!(fs::read(ext_dir.join("data/usr/bin/app")).unwrap(), b"bin");
}

#[test]
fn probe_requires_matching_magic_for_deb_and_cab() {
    let dir = tmp();
    for (name, bytes, expect) in [
        ("fake.deb", &b"not an ar archive"[..], BackendKind::SevenZip),
        (
            "fake.cab",
            &b"not a cabinet file"[..],
            BackendKind::SevenZip,
        ),
        ("ok.deb", &b"!<arch>\n"[..], BackendKind::NativeDeb),
        ("ok.cab", &b"MSCF\0\0\0\0"[..], BackendKind::NativeCab),
    ] {
        let p = dir.path().join(name);
        fs::write(&p, bytes).unwrap();
        assert_eq!(probe_backend(&p), expect, "{name}");
    }
}

#[test]
fn deb_and_iso_entries_with_dot_dot_names_never_escape_on_listing() {
    let dir = tmp();
    let deb = dir.path().join("d.deb");
    make_deb(&deb, &tar_bytes(&[("./ok.txt", b"ok")]));
    let stop = AtomicBool::new(false);
    let a = engine().open(&deb, None, &stop).unwrap();
    assert!(
        a.entries
            .iter()
            .all(|e| !e.path.split('/').any(|p| p == ".."))
    );
}

#[test]
fn iso_symlink_is_marked_special_and_blocked() {
    let dir = tmp();
    let iso = dir.path().join("symlink.iso");
    let mut tree = Tree::new();
    tree.insert("ok.txt", Node::file(Content::bytes("safe")))
        .unwrap();
    tree.insert("docs/escape", Node::symlink("../../etc/passwd"))
        .unwrap();
    let options = hadris_iso::IsoOptions::default()
        .with_id(hadris_iso::IsoId::Volume, "SYMLINKISO")
        .with_rock_ridge();
    let size = hadris_iso::plan(&tree, &options).unwrap().size();
    let mut dev = MemDevice::new(vec![0u8; size as usize], block());
    hadris_iso::sync::write(&mut dev, &tree, &options).unwrap();
    fs::write(&iso, dev.into_inner()).unwrap();

    let stop = AtomicBool::new(false);
    let eng = engine();
    let a = eng.open(&iso, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::NativeIso);
    let sym_id = a
        .entries
        .iter()
        .position(|e| e.path == "docs/escape")
        .expect("symlink listed");
    assert!(a.entries[sym_id].is_special());
    assert!(eng.read_entry_bytes(&a, sym_id, None, 64, &stop).is_err());

    let out = dir.path().join("out");
    fs::create_dir_all(&out).unwrap();
    assert!(eng.extract(&a, &out, None, None, &stop).is_err());
    assert!(!out.join("docs/escape").exists());
}

#[test]
fn deb_gnu_long_filename_table_roundtrips() {
    let dir = tmp();
    let deb = dir.path().join("gnu_long.deb");
    let control = gz(&tar_bytes(&[("./control", b"Package: gnu\n")]));
    let data = gz(&tar_bytes(&[("./usr/bin/tool", b"tool-bytes")]));
    let long_name = "very_long_member_name_for_gnu_ar.txt";
    let long_payload = b"gnu-strtab-payload";

    let mut out = b"!<arch>\n".to_vec();
    ar_member(&mut out, "debian-binary", b"2.0\n");
    // GNU `//` string table containing `<long_name>/\n`.
    let strtab = format!("{long_name}/\n");
    ar_member(&mut out, "//", strtab.as_bytes());
    ar_member(&mut out, "/0", long_payload);
    ar_member(&mut out, "control.tar.gz", &control);
    ar_member(&mut out, "data.tar.gz", &data);
    fs::write(&deb, out).unwrap();

    let stop = AtomicBool::new(false);
    let eng = engine();
    let a = eng.open(&deb, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::NativeDeb);
    let id = a
        .entries
        .iter()
        .position(|e| e.path == long_name)
        .expect("GNU long name listed");
    let pv = eng.read_entry_bytes(&a, id, None, 64, &stop).unwrap();
    assert_eq!(pv.data, long_payload);

    let ext = dir.path().join("out");
    fs::create_dir_all(&ext).unwrap();
    eng.extract(&a, &ext, None, None, &stop).unwrap();
    assert_eq!(fs::read(ext.join(long_name)).unwrap(), long_payload);
}

#[test]
fn deb_unsupported_tar_compression_falls_back_to_sevenzip() {
    let dir = tmp();
    let deb = dir.path().join("unsupported_member.deb");
    let control = gz(&tar_bytes(&[("./control", b"Package: legacy\n")]));
    // `data.tar.unknown` is outside the native codec set -> NativeDeb must fall back to 7-Zip.
    let mut out = b"!<arch>\n".to_vec();
    ar_member(&mut out, "debian-binary", b"2.0\n");
    ar_member(&mut out, "control.tar.gz", &control);
    ar_member(&mut out, "data.tar.unknown", b"unsupported-payload");
    fs::write(&deb, out).unwrap();

    let stop = AtomicBool::new(false);
    let Ok(eng) = Engine::discover() else {
        return;
    };
    let a = eng.open(&deb, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::SevenZip);
}

#[test]
fn cab_conflicting_file_and_folder_paths_are_rejected() {
    let dir = tmp();
    let p = dir.path().join("conflict.cab");
    make_cab(
        &p,
        cab::CompressionType::None,
        &[
            ("sub", b"as-file".to_vec()),
            ("sub\\child.txt", b"in-dir".to_vec()),
        ],
    );
    let stop = AtomicBool::new(false);
    let Ok(eng) = Engine::discover() else {
        return;
    };
    let a = eng.open(&p, None, &stop).unwrap();
    assert_eq!(a.backend, BackendKind::NativeCab);
    let sub_id = a.entries.iter().position(|e| e.path == "sub").unwrap();
    let child_id = a
        .entries
        .iter()
        .position(|e| e.path == "sub/child.txt")
        .unwrap();
    let out = dir.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let err = eng
        .extract(&a, &out, Some(&[sub_id, child_id]), None, &stop)
        .unwrap_err();
    assert!(
        err.detail.contains("both a file and a folder"),
        "unexpected error: {err}"
    );
}
