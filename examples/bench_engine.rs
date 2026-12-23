#![forbid(unsafe_code)]

use mithrilzip::archive::{BackendKind, Engine};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Instant,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn fill_semi_compressible(&mut self, buf: &mut [u8]) {
        // Realistic mix: repeating structured text/code lines with varied tokens (~45-55% ratio).
        const TOKENS: &[&[u8]] = &[
            b"module::engine::extract_block ",
            b"status=ok checksum=0x",
            b"path=assets/textures/level_",
            b" {\"id\":",
            b",\"flags\":[\"fast\",\"parallel\"],\"ratio\":0.48}\n",
            b"fn process_chunk(buf: &mut [u8]) -> Result<usize> {\n",
        ];
        let mut pos = 0;
        while pos < buf.len() {
            let tok = TOKENS[(self.next() as usize) % TOKENS.len()];
            let n = tok.len().min(buf.len() - pos);
            buf[pos..pos + n].copy_from_slice(&tok[..n]);
            pos += n;
            if pos + 8 <= buf.len() {
                let hex = format!("{:08x}", (self.next() & 0xffff_ffff) as u32);
                buf[pos..pos + 8].copy_from_slice(hex.as_bytes());
                pos += 8;
            }
        }
    }
}

fn generate_corpus(dir: &Path) {
    fs::create_dir_all(dir).expect("create bench dir");
    let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);

    // 1. cold_10k.zip: 10,000 files across 100 directories (~2 KiB each)
    let cold_10k = dir.join("cold_10k.zip");
    if !cold_10k.is_file() {
        let mut zw = ZipWriter::new(File::create(&cold_10k).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut buf = vec![0u8; 2048];
        for i in 0..10_000usize {
            rng.fill_semi_compressible(&mut buf);
            zw.start_file(format!("pkg_{:03}/item_{:05}.txt", i / 100, i), opt)
                .unwrap();
            zw.write_all(&buf).unwrap();
        }
        zw.finish().unwrap();
    }

    // 2. small_5k.zip: 5,000 mod/code-style files (~20 KiB each, ~100 MiB total uncompressed)
    let small_5k = dir.join("small_5k.zip");
    if !small_5k.is_file() {
        let mut zw = ZipWriter::new(File::create(&small_5k).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let mut buf = vec![0u8; 20 * 1024];
        for i in 0..5_000usize {
            rng.fill_semi_compressible(&mut buf);
            zw.start_file(format!("src/mod_{:02}/file_{:04}.rs", i / 100, i), opt)
                .unwrap();
            zw.write_all(&buf).unwrap();
        }
        zw.finish().unwrap();
    }

    // 3. large_250mb.zip + large_250mb.tar.zst: 16 mixed files totaling 256 MiB
    let large_zip = dir.join("large_250mb.zip");
    let large_tzst = dir.join("large_250mb.tar.zst");
    if !large_zip.is_file() || !large_tzst.is_file() {
        let mut zw = ZipWriter::new(File::create(&large_zip).unwrap());
        let opt = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let zst_enc =
            zstd::stream::write::Encoder::new(File::create(&large_tzst).unwrap(), 3).unwrap();
        let mut tb = tar::Builder::new(zst_enc);

        let chunk_size = 16 * 1024 * 1024; // 16 MiB per file x 16 = 256 MiB
        let mut buf = vec![0u8; chunk_size];
        for i in 0..16usize {
            rng.fill_semi_compressible(&mut buf);
            let name = format!("assets/bundle_{i:02}.pak");

            zw.start_file(&name, opt).unwrap();
            zw.write_all(&buf).unwrap();

            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(buf.len() as u64);
            hdr.set_mode(0o644);
            hdr.set_mtime(1_700_000_000);
            hdr.set_cksum();
            tb.append_data(&mut hdr, &name, buf.as_slice()).unwrap();
        }
        zw.finish().unwrap();
        let zst_enc = tb.into_inner().unwrap();
        zst_enc.finish().unwrap();
    }
}

fn discover_7z() -> PathBuf {
    if let Some(p) = env::var_os("MITHRILZIP_7ZIP").map(PathBuf::from)
        && p.is_file()
    {
        return p;
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        let p = home.join(".local/lib/mithrilzip/engine/7zz");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("7zz")
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "Usage: bench_engine <generate|list-native|extract-native|preview-native|preview-7z> ..."
        );
        std::process::exit(2);
    }

    let engine = Engine::new(discover_7z());
    let stop = AtomicBool::new(false);

    match args[1].as_str() {
        "generate" => {
            let dir = PathBuf::from(&args[2]);
            let t0 = Instant::now();
            generate_corpus(&dir);
            println!("generated_ms={:.3}", t0.elapsed().as_secs_f64() * 1000.0);
        }
        "list-native" => {
            let path = PathBuf::from(&args[2]);
            let t0 = Instant::now();
            let archive = engine.open(&path, None, &stop).expect("open archive");
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(
                matches!(
                    archive.backend,
                    BackendKind::NativeZip | BackendKind::NativeTar
                ),
                "expected native backend, got {:?}",
                archive.backend
            );
            println!("{ms:.3}");
        }
        "extract-native" => {
            let path = PathBuf::from(&args[2]);
            let dest = PathBuf::from(&args[3]);
            fs::create_dir_all(&dest).unwrap();
            let t0 = Instant::now();
            let archive = engine.open(&path, None, &stop).expect("open archive");
            assert!(
                matches!(
                    archive.backend,
                    BackendKind::NativeZip | BackendKind::NativeTar
                ),
                "expected native backend, got {:?}",
                archive.backend
            );
            engine
                .extract(&archive, &dest, None, None, &stop)
                .expect("extract archive");
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            println!("{ms:.3}");
        }
        "preview-native" => {
            let path = PathBuf::from(&args[2]);
            let count: usize = args[3].parse().unwrap();
            let archive = engine.open(&path, None, &stop).expect("open archive");
            assert_eq!(archive.backend, BackendKind::NativeZip);
            let files: Vec<usize> = archive
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.directory)
                .map(|(i, _)| i)
                .collect();
            let stride = (files.len() / count.max(1)).max(1);
            let t0 = Instant::now();
            let mut total_bytes = 0usize;
            for i in 0..count {
                let id = files[(i * stride) % files.len()];
                let p = engine
                    .read_entry_bytes(&archive, id, None, 512 * 1024, &stop)
                    .expect("native preview");
                total_bytes += p.data.len();
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(total_bytes > 0);
            println!("{ms:.3}");
        }
        "preview-7z" => {
            let path = PathBuf::from(&args[2]);
            let count: usize = args[3].parse().unwrap();
            let seven_z = discover_7z();
            let archive = engine.open(&path, None, &stop).expect("open archive");
            let files: Vec<&str> = archive
                .entries
                .iter()
                .filter(|e| !e.directory)
                .map(|e| e.path.as_str())
                .collect();
            let stride = (files.len() / count.max(1)).max(1);
            let t0 = Instant::now();
            let mut total_bytes = 0usize;
            for i in 0..count {
                let name = files[(i * stride) % files.len()];
                let out = Command::new(&seven_z)
                    .args(["x", "-so", "-bb0", "-bsp0", "-y", "-p", "--"])
                    .arg(&path)
                    .arg(name)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                    .expect("7zz preview");
                assert!(out.status.success(), "7zz x -so failed for {name}");
                total_bytes += out.stdout.len();
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(total_bytes > 0);
            println!("{ms:.3}");
        }
        other => {
            eprintln!("Unknown subcommand: {other}");
            std::process::exit(2);
        }
    }
}
