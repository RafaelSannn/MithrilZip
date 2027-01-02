use super::{Entry, Error, Result, parent};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(super) struct Listing {
    pub(super) format: String,
    pub(super) entries: Vec<Entry>,
    pub(super) hidden: usize,
    pub(super) encrypted: bool,
    pub(super) headers: bool,
    pub(super) volumes: bool,
    pub(super) comment: Option<String>,
}

impl Listing {
    pub(super) fn parse(output: &str, source: &Path) -> Result<Self> {
        let (head, body) = output
            .split_once("----------")
            .ok_or_else(|| Error::new("Invalid 7-Zip listing."))?;
        let format = head
            .lines()
            .filter_map(|line| line.strip_prefix("Type = "))
            .next_back()
            .ok_or_else(|| Error::new("7-Zip did not identify the archive format."))?
            .to_ascii_lowercase();
        let mut listing = Self {
            format,
            entries: Vec::new(),
            hidden: 0,
            encrypted: false,
            headers: head.contains("Enter password"),
            volumes: head.lines().any(|line| line.starts_with("Volumes = ")),
            comment: parse_header_comment(head),
        };
        let mut fields = HashMap::new();
        for line in body.lines().chain([""]) {
            if line.is_empty() {
                listing.finish(&fields, source);
                fields.clear();
            } else if let Some((key, value)) = line.split_once(" = ") {
                fields.entry(key).or_insert(value);
            }
        }
        Ok(listing)
    }

    fn finish(&mut self, fields: &HashMap<&str, &str>, source: &Path) {
        let get = |key| fields.get(key).copied().unwrap_or("");
        let mut stored = get("Path").to_owned();
        if stored.is_empty() && fields.contains_key("Size") && stream(&self.format) {
            stored = stream_name(source, &self.format);
        }
        if stored.is_empty() {
            return;
        }
        let attrs = get("Attributes");
        let dos = attrs.split(' ').next().unwrap_or("");
        let mode = get("Mode");
        let directory = get("Folder") == "+"
            || dos.contains('D')
            || mode.starts_with('d')
            || stored.ends_with(['/', '\\']);
        let Some(path) = normalize(&stored) else {
            self.hidden += 1;
            return;
        };
        if path.is_empty() {
            if !directory {
                self.hidden += 1;
            }
            return;
        }
        let encrypted = get("Encrypted") == "+";
        self.encrypted |= encrypted;
        let special = ["Symbolic Link", "Hard Link", "Reparse Point"]
            .iter()
            .any(|key| !get(key).is_empty())
            || mode.starts_with(['l', 'b', 'c', 'p', 's'])
            || attrs.contains(" lrw")
            || dos.contains('L');
        let display_mode = if !mode.is_empty() {
            mode.to_owned()
        } else {
            attrs.to_owned()
        };
        self.entries.push(Entry {
            path,
            directory,
            size: get("Size").parse().ok(),
            packed_size: get("Packed Size").parse().ok(),
            modified: get("Modified").to_owned(),
            crc: get("CRC").trim().to_owned(),
            method: get("Method").trim().to_owned(),
            mode: display_mode,
            encrypted,
            stored: Some(stored),
            special,
            native_index: None,
        });
    }
}

pub(super) fn parse_header_comment(head: &str) -> Option<String> {
    let mut lines = head.lines().peekable();
    let mut found: Option<String> = None;
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix("Comment =") else {
            continue;
        };
        let inline = rest.trim();
        if !inline.is_empty() {
            found = Some(inline.to_owned());
            continue;
        }
        if lines.peek().is_some_and(|next| next.trim() == "{") {
            let _ = lines.next();
            let mut body = Vec::new();
            for next in lines.by_ref() {
                if next.trim() == "}" {
                    break;
                }
                body.push(next.trim_end_matches('\r'));
            }
            let joined = body.join("\n");
            let trimmed = joined.trim();
            if !trimmed.is_empty() {
                found = Some(trimmed.to_owned());
            }
        }
    }
    found
}

type Index = (Vec<Entry>, HashMap<String, Vec<usize>>, HashSet<String>);
pub(super) fn index(mut entries: Vec<Entry>) -> Index {
    let mut paths = HashSet::new();
    let mut duplicates = HashSet::new();
    for entry in &entries {
        if !paths.insert(entry.path.clone()) {
            duplicates.insert(entry.path.clone());
        }
    }
    let count = entries.len();
    for id in 0..count {
        let mut folder = parent(&entries[id].path).to_owned();
        while !folder.is_empty() && paths.insert(folder.clone()) {
            entries.push(Entry {
                path: folder.clone(),
                directory: true,
                size: None,
                packed_size: None,
                modified: String::new(),
                crc: String::new(),
                method: String::new(),
                mode: String::new(),
                encrypted: false,
                stored: None,
                special: false,
                native_index: None,
            });
            folder = parent(&folder).to_owned();
        }
    }
    let mut folders: HashMap<String, Vec<usize>> = HashMap::from([(String::new(), Vec::new())]);
    for (id, entry) in entries.iter().enumerate() {
        folders
            .entry(parent(&entry.path).to_owned())
            .or_default()
            .push(id);
        if entry.directory {
            folders.entry(entry.path.clone()).or_default();
        }
    }
    (entries, folders, duplicates)
}

pub(super) fn stream(format: &str) -> bool {
    matches!(
        format,
        "gzip" | "bzip2" | "xz" | "lzma" | "z" | "zstd" | "lz4" | "brotli"
    )
}
fn stream_name(source: &Path, format: &str) -> String {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let ext = source
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = match (format, ext.as_str()) {
        ("gzip", "tgz" | "tpz" | "apk")
        | ("bzip2", "tbz" | "tbz2")
        | ("xz", "txz")
        | ("zstd", "tzst")
        | ("lz4", "tlz4")
        | ("brotli", "tbr")
        | ("z", "taz") => ".tar",
        (_, "") => "~",
        _ => "",
    };
    if suffix == "~" {
        format!("{name}~")
    } else {
        format!("{stem}{suffix}")
    }
}
pub(super) fn is_tar_stream(entry: &Entry, source: &Path) -> bool {
    let source = source.to_string_lossy().to_ascii_lowercase();
    entry.name().to_ascii_lowercase().ends_with(".tar")
        || [
            ".tar.gz",
            ".tgz",
            ".tar.bz2",
            ".tbz",
            ".tbz2",
            ".tar.xz",
            ".txz",
            ".tar.zst",
            ".tzst",
            ".tar.lz4",
            ".tlz4",
            ".tar.br",
            ".tbr",
            ".tar.lzma",
            ".tar.z",
            ".taz",
            ".tpz",
        ]
        .iter()
        .any(|suffix| source.ends_with(suffix))
}

pub(super) fn normalize(path: &str) -> Option<String> {
    if path.starts_with(['/', '\\']) || path.chars().any(char::is_control) {
        return None;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        if part == ".." {
            return None;
        }
        if !part.is_empty() && part != "." {
            parts.push(part);
        }
    }
    Some(parts.join("/"))
}

pub(super) fn safe_path(root: &Path, relative: &str) -> Result<PathBuf> {
    let mut output = root.to_path_buf();
    for part in relative.split('/') {
        if !valid_name(part) {
            return Err(Error::new(format!("Incompatible file name: {relative}")));
        }
        output.push(part);
    }
    Ok(output)
}

pub fn valid_name(name: &str) -> bool {
    valid_name_for_platform(name, cfg!(windows))
}

pub(crate) fn valid_name_for_platform(name: &str, is_windows: bool) -> bool {
    if name.is_empty() || matches!(name, "." | "..") || name.chars().any(char::is_control) {
        return false;
    }
    if !is_windows {
        return true;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
        && !name.ends_with([' ', '.'])
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix))
}

pub(super) fn disk_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_uppercase()
    } else {
        name.to_owned()
    }
}

pub(super) fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
pub(super) fn is_regular(meta: &fs::Metadata) -> bool {
    meta.is_file() && !is_reparse(meta)
}

pub(super) fn verify(
    destination: &Path,
    mut expected: HashMap<&str, Option<&Entry>>,
) -> Result<()> {
    let mut pending = vec![destination.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for item in fs::read_dir(directory)? {
            let path = item?.path();
            let relative = path
                .strip_prefix(destination)
                .expect("inside staging")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let meta = fs::symlink_metadata(&path)?;
            let planned = expected
                .remove(relative.as_str())
                .ok_or_else(|| Error::new(format!("Unexpected extracted item: {relative}")))?;
            if is_reparse(&meta) {
                return Err(Error::new(format!("Unexpected file link: {relative}")));
            }
            if meta.is_dir() && planned.is_none_or(|item| item.directory) {
                pending.push(path);
            } else if !meta.is_file()
                || !planned.is_some_and(|item| {
                    !item.directory && item.size.is_none_or(|size| meta.len() == size)
                })
            {
                return Err(Error::new(format!(
                    "Incorrect extracted contents: {relative}"
                )));
            }
        }
    }
    for (path, item) in expected {
        if item.is_some_and(|item| !item.directory) {
            return Err(Error::new(format!("Missing extracted item: {path}")));
        }
        fs::create_dir_all(safe_path(destination, path)?)?;
    }
    Ok(())
}

pub(super) fn arg(value: impl Into<OsString>) -> OsString {
    value.into()
}
pub(super) fn flag(prefix: &str, path: &Path) -> OsString {
    let mut flag = arg(prefix);
    flag.push(path);
    flag
}
pub(super) fn write_list<'a>(
    stage: &Path,
    paths: impl Iterator<Item = &'a str>,
) -> Result<PathBuf> {
    let path = stage.join("selection.lst");
    let mut file = io::BufWriter::new(fs::File::create(&path)?);
    for name in paths {
        writeln!(file, "{name}")?;
    }
    file.flush()?;
    Ok(path)
}

pub(super) fn inputs(paths: &[PathBuf], target: &Path) -> Result<Vec<String>> {
    if paths.is_empty() {
        return Err(Error::new("Select at least one source."));
    }
    let target = disk_key(&env::current_dir()?.join(target).to_string_lossy());
    let mut names = HashSet::new();
    let mut inputs = Vec::new();
    for item in paths {
        let path = env::current_dir()?.join(item);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| Error::new("Invalid source file name."))?;
        if !valid_name(name) || !names.insert(disk_key(name)) {
            return Err(Error::new(format!(
                "Duplicate or incompatible source name: {name}"
            )));
        }
        let value = path
            .to_str()
            .ok_or_else(|| Error::new("A source path is not Unicode."))?;
        if value.chars().any(char::is_control) {
            return Err(Error::new("Incompatible source path."));
        }
        let key = disk_key(value);
        if target == key
            || target
                .strip_prefix(&key)
                .is_some_and(|rest| rest.starts_with(std::path::MAIN_SEPARATOR))
        {
            return Err(Error::new(
                "Choose a destination outside the selected source folders.",
            ));
        }
        fs::metadata(&path)?;
        inputs.push(value.to_owned());
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_name_enforces_windows_rules_and_keeps_posix_names_on_linux() {
        // Common invalid names on all platforms.
        for bad in ["", ".", "..", "a\0b", "line\nbreak"] {
            assert!(!valid_name_for_platform(bad, false));
            assert!(!valid_name_for_platform(bad, true));
        }

        // POSIX allows colons (timestamps, manpages) and Windows device names like `aux`.
        for posix_ok in [
            "backup_19:30.log",
            "aux",
            "AUX",
            "con.txt",
            "man:3",
            "trailing.",
        ] {
            assert!(
                valid_name_for_platform(posix_ok, false),
                "Linux should allow {posix_ok:?}"
            );
        }

        // Windows blocks ADS (:), reserved device names, invalid chars, and trailing space/dot.
        for win_bad in [
            "CON",
            "PRN",
            "AUX",
            "NUL",
            "CONIN$",
            "CONOUT$",
            "COM1",
            "COM9",
            "LPT1",
            "LPT9",
            "con.txt",
            "NUL.log",
            "safe.txt:Zone.Identifier",
            "payload.txt:hidden.exe",
            "backup_19:30.log",
            "bad<name>",
            "trailing ",
            "trailing.",
        ] {
            assert!(
                !valid_name_for_platform(win_bad, true),
                "Windows must reject {win_bad:?}"
            );
        }

        assert!(valid_name_for_platform("normal_file-01.tar.xz", true));
        assert!(valid_name_for_platform("normal_file-01.tar.xz", false));
    }
}
