use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Auto,
    Background,
    Turbo,
}

impl Profile {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Background, Self::Turbo];

    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Background => "background",
            Self::Turbo => "turbo",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|profile| profile.key() == key)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Load {
    pub cpu_percent: Option<u8>,
    pub available_ram: Option<u64>,
    pub total_ram: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub threads: usize,
    pub parallel: bool,
    pub background: bool,
    pub(crate) compression_memory_mib: Option<u64>,
}

impl Plan {
    pub(crate) fn paired_threads(self) -> Option<[usize; 2]> {
        (self.parallel && self.threads >= 2).then(|| {
            let first = self.threads / 2;
            [first, self.threads - first]
        })
    }
}

struct Sample {
    at: Instant,
    cpu: Option<(u64, u64)>,
    load: Load,
}

impl Sample {
    fn new() -> Self {
        let (available_ram, total_ram) = memory();
        Self {
            at: Instant::now(),
            cpu: cpu_times(),
            load: Load {
                cpu_percent: None,
                available_ram,
                total_ram,
            },
        }
    }

    fn refresh(&mut self) -> Load {
        if self.at.elapsed() < Duration::from_millis(250) {
            return self.load;
        }
        let mut next = Self::new();
        next.load.cpu_percent = self
            .cpu
            .zip(next.cpu)
            .and_then(|((previous_idle, previous_total), (idle, total))| {
                let total = total.checked_sub(previous_total)?;
                let idle = idle.checked_sub(previous_idle)?;
                total
                    .checked_sub(idle)?
                    .saturating_mul(100)
                    .checked_div(total)
                    .map(|percent| percent as u8)
            })
            .map(|percent| {
                // React immediately to higher load and require sustained headroom before scaling up.
                self.load
                    .cpu_percent
                    .map_or(percent, |old| {
                        ((u16::from(old) + u16::from(percent)) / 2) as u8
                    })
                    .max(percent)
            });
        *self = next;
        self.load
    }
}

#[derive(Clone)]
pub struct Controller {
    profile: Arc<AtomicU8>,
    sample: Arc<Mutex<Sample>>,
    logical_cpus: usize,
}

impl Controller {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile: Arc::new(AtomicU8::new(profile as u8)),
            sample: Arc::new(Mutex::new(Sample::new())),
            logical_cpus: thread::available_parallelism().map_or(1, usize::from),
        }
    }

    pub fn profile(&self) -> Profile {
        Profile::ALL[usize::from(self.profile.load(Ordering::Relaxed))]
    }

    pub fn set_profile(&self, profile: Profile) {
        self.profile.store(profile as u8, Ordering::Relaxed);
    }

    pub fn load(&self) -> Load {
        self.sample
            .lock()
            .map_or_else(|_| Load::default(), |mut sample| sample.refresh())
    }

    pub fn logical_cpus(&self) -> usize {
        self.logical_cpus
    }

    pub fn plan(&self) -> Plan {
        plan(self.profile(), self.logical_cpus, self.load())
    }
}

pub(crate) fn plan(profile: Profile, logical: usize, load: Load) -> Plan {
    const GIB: u64 = 1024 * 1024 * 1024;
    let low_ram = load
        .available_ram
        .is_some_and(|ram| ram < GIB.max(load.total_ram.unwrap_or(0) / 8));
    let background =
        profile == Profile::Background || low_ram || load.cpu_percent.is_some_and(|cpu| cpu >= 70);
    let parallel = !background
        && logical >= 6
        && load
            .available_ram
            .is_some_and(|ram| ram >= (2 * GIB).max(load.total_ram.unwrap_or(0) / 5))
        && match profile {
            Profile::Auto => load.cpu_percent.is_some_and(|cpu| cpu <= 35),
            Profile::Turbo => load.cpu_percent.is_none_or(|cpu| cpu <= 55),
            Profile::Background => false,
        };
    let capacity = logical.saturating_sub(2).max(1);
    let threads = if background {
        capacity.min(if low_ram { 1 } else { 2 })
    } else if profile == Profile::Turbo && load.available_ram.is_some_and(|ram| ram >= 4 * GIB) {
        capacity.min(8)
    } else {
        capacity.min(4)
    };
    let compression_memory_mib = load.available_ram.map(|available| {
        let reserve = GIB.max(load.total_ram.unwrap_or(0) / 8);
        let share = if background { 4 } else { 2 };
        (available.saturating_sub(reserve) / share / (1024 * 1024)).max(64)
    });
    Plan {
        threads,
        parallel,
        background,
        compression_memory_mib,
    }
}

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

#[cfg(windows)]
fn memory() -> (Option<u64>, Option<u64>) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut info = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut info) } == 0 {
        return (None, None);
    }
    (Some(info.ullAvailPhys), Some(info.ullTotalPhys))
}

#[cfg(not(windows))]
fn cpu_times() -> Option<(u64, u64)> {
    let data = std::fs::read_to_string("/proc/stat").ok()?;
    let mut values = data.lines().next()?.split_whitespace();
    if values.next()? != "cpu" {
        return None;
    }
    let times = values
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Some((
        times.get(3)? + times.get(4).unwrap_or(&0),
        times.iter().sum(),
    ))
}

#[cfg(not(windows))]
fn memory() -> (Option<u64>, Option<u64>) {
    let Ok(data) = std::fs::read_to_string("/proc/meminfo") else {
        return (None, None);
    };
    let value = |key: &str| {
        data.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    (value("MemAvailable:"), value("MemTotal:"))
}

#[cfg(windows)]
pub fn fast_destination(path: &Path) -> bool {
    use std::{
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        ptr,
    };
    use windows_sys::Win32::{
        Storage::FileSystem::{GetVolumeNameForVolumeMountPointW, GetVolumePathNameW},
        System::{
            IO::DeviceIoControl,
            Ioctl::{
                DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY,
                PropertyStandardQuery, STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
            },
        },
    };
    let path = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut mount = vec![0_u16; 32768];
    let mut volume = [0_u16; 128];
    // The volume GUID bypasses drive-letter aliases and resolves mounted volumes.
    if unsafe { GetVolumePathNameW(path.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) } == 0
        || unsafe {
            GetVolumeNameForVolumeMountPointW(
                mount.as_ptr(),
                volume.as_mut_ptr(),
                volume.len() as u32,
            )
        } == 0
    {
        return false;
    }
    let length = volume
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(volume.len());
    if length == 0 || volume[length - 1] != u16::from(b'\\') {
        return false;
    }
    use std::os::windows::ffi::OsStringExt;
    let volume = std::ffi::OsString::from_wide(&volume[..length - 1]);
    let Ok(handle) = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .open(volume)
    else {
        return false;
    };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut reply = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut written = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            ptr::from_ref(&query).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            ptr::from_mut(&mut reply).cast(),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut written,
            ptr::null_mut(),
        )
    };
    ok != 0
        && written as usize >= size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()
        && !reply.IncursSeekPenalty
}

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct MountEntry {
    major: u32,
    minor: u32,
    mount_point: String,
    fs_type: String,
    source: String,
}

#[cfg(any(target_os = "linux", test))]
fn linux_dev_major(dev: u64) -> u32 {
    (((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff)) as u32
}

#[cfg(any(target_os = "linux", test))]
fn linux_dev_minor(dev: u64) -> u32 {
    ((dev & 0xff) | ((dev >> 12) & !0xff)) as u32
}

#[cfg(any(target_os = "linux", test))]
fn unescape_mountinfo_field(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let d0 = bytes[i + 1];
            let d1 = bytes[i + 2];
            let d2 = bytes[i + 3];
            if (b'0'..=b'7').contains(&d0)
                && (b'0'..=b'7').contains(&d1)
                && (b'0'..=b'7').contains(&d2)
            {
                let val = ((d0 - b'0') << 6) | ((d1 - b'0') << 3) | (d2 - b'0');
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(any(target_os = "linux", test))]
fn parse_mountinfo_for_path(mountinfo: &str, canonical_path: &str) -> Option<MountEntry> {
    let mut best: Option<MountEntry> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let mut lfields = left.split(' ');
        let _mount_id = lfields.next()?;
        let _parent_id = lfields.next()?;
        let dev_str = lfields.next()?;
        let _root = lfields.next()?;
        let raw_mp = lfields.next()?;
        let (maj_s, min_s) = dev_str.split_once(':')?;
        let (Ok(major), Ok(minor)) = (maj_s.parse::<u32>(), min_s.parse::<u32>()) else {
            continue;
        };
        let mount_point = unescape_mountinfo_field(raw_mp);
        let matches = mount_point == "/"
            || canonical_path == mount_point
            || canonical_path
                .strip_prefix(&mount_point)
                .is_some_and(|rest| rest.starts_with('/'));
        if !matches {
            continue;
        }
        let mut rfields = right.split(' ');
        let Some(fs_type) = rfields.next() else {
            continue;
        };
        let Some(raw_source) = rfields.next() else {
            continue;
        };
        let replace = best
            .as_ref()
            .is_none_or(|prev| mount_point.len() >= prev.mount_point.len());
        if replace {
            best = Some(MountEntry {
                major,
                minor,
                mount_point,
                fs_type: fs_type.to_owned(),
                source: unescape_mountinfo_field(raw_source),
            });
        }
    }
    best
}

#[cfg(any(target_os = "linux", test))]
fn is_memory_fs(fs_type: &str) -> bool {
    matches!(fs_type, "tmpfs" | "ramfs")
}

#[cfg(any(target_os = "linux", test))]
fn is_sysfs_block_non_rotational(
    dev_dir: &Path,
    visited: &mut std::collections::HashSet<std::path::PathBuf>,
    depth: usize,
) -> Option<bool> {
    if depth > 8 {
        return None;
    }
    let resolved = std::fs::canonicalize(dev_dir).unwrap_or_else(|_| dev_dir.to_path_buf());
    if !visited.insert(resolved.clone()) {
        return None;
    }

    // Stacked devices (LUKS/dm-crypt, LVM, mdadm RAID) expose underlying block devices under slaves/.
    let slaves_dir = resolved.join("slaves");
    if let Ok(entries) = std::fs::read_dir(&slaves_dir) {
        let mut slaves = Vec::new();
        for entry in entries.flatten() {
            slaves.push(entry.path());
        }
        if !slaves.is_empty() {
            for slave in slaves {
                if is_sysfs_block_non_rotational(&slave, visited, depth + 1) != Some(true) {
                    return Some(false);
                }
            }
            return Some(true);
        }
    }

    // Direct queue/rotational on whole disk or virtual block device.
    if let Ok(rot) = std::fs::read_to_string(resolved.join("queue").join("rotational")) {
        return match rot.trim() {
            "0" => Some(true),
            "1" => Some(false),
            _ => None,
        };
    }

    // Partitions (e.g. nvme0n1p2, sda1) inherit queue/rotational from their parent disk directory.
    if let Some(parent) = resolved.parent()
        && parent.join("queue").join("rotational").is_file()
    {
        return is_sysfs_block_non_rotational(parent, visited, depth + 1);
    }

    None
}

#[cfg(target_os = "linux")]
pub fn fast_destination(path: &Path) -> bool {
    use std::os::linux::fs::MetadataExt;

    // Walk up to the closest existing ancestor so non-existent output folders still resolve.
    let mut probe = path;
    while !probe.exists() {
        let Some(parent) = probe.parent() else {
            return false;
        };
        probe = parent;
    }
    let Ok(canonical) = std::fs::canonicalize(probe) else {
        return false;
    };
    let canonical_str = canonical.to_string_lossy();
    let mount = std::fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .and_then(|text| parse_mountinfo_for_path(&text, &canonical_str));

    if mount.as_ref().is_some_and(|m| is_memory_fs(&m.fs_type)) {
        return true;
    }

    let (mut major, mut minor) = std::fs::metadata(&canonical)
        .map(|meta| {
            let dev = meta.st_dev();
            (linux_dev_major(dev), linux_dev_minor(dev))
        })
        .unwrap_or((0, 0));

    // Btrfs and other anonymous-dev filesystems report st_dev major == 0; resolve via mount source.
    let mut sysfs_candidate: Option<std::path::PathBuf> = None;
    if major == 0
        && let Some(ref m) = mount
    {
        if m.major != 0 {
            major = m.major;
            minor = m.minor;
        } else if m.source.starts_with('/') {
            if let Ok(src_meta) = std::fs::metadata(&m.source) {
                let rdev = src_meta.st_rdev();
                let rmaj = linux_dev_major(rdev);
                let rmin = linux_dev_minor(rdev);
                if rmaj != 0 {
                    major = rmaj;
                    minor = rmin;
                }
            }
            if major == 0
                && let Some(name) = Path::new(&m.source).file_name()
            {
                let class_path = Path::new("/sys/class/block").join(name);
                if class_path.exists() {
                    sysfs_candidate = Some(class_path);
                }
            }
        }
    }

    let dev_dir = if major != 0 {
        std::path::PathBuf::from(format!("/sys/dev/block/{major}:{minor}"))
    } else if let Some(candidate) = sysfs_candidate {
        candidate
    } else {
        return false;
    };

    let mut visited = std::collections::HashSet::new();
    is_sysfs_block_non_rotational(&dev_dir, &mut visited, 0).unwrap_or(false)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn fast_destination(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_headroom_for_the_foreground() {
        let idle = Load {
            cpu_percent: Some(10),
            available_ram: Some(8 << 30),
            total_ram: Some(16 << 30),
        };
        assert!(plan(Profile::Auto, 16, idle).parallel);
        assert_eq!(plan(Profile::Turbo, 6, idle).paired_threads(), Some([2, 2]));
        assert_eq!(plan(Profile::Turbo, 5, idle).paired_threads(), None);
        let gaming = Load {
            cpu_percent: Some(80),
            ..idle
        };
        assert_eq!(plan(Profile::Auto, 16, gaming).threads, 2);
        assert!(!plan(Profile::Turbo, 16, gaming).parallel);
        let memory_pressure = Load {
            available_ram: Some(900 << 20),
            ..idle
        };
        assert_eq!(plan(Profile::Turbo, 16, memory_pressure).threads, 1);
        assert!(plan(Profile::Background, 16, idle).background);
        assert!(!plan(Profile::Background, 16, idle).parallel);
        assert_eq!(plan(Profile::Turbo, 1, idle).threads, 1);
    }

    #[test]
    fn parses_linux_mountinfo_for_btrfs_tmpfs_luks_and_escaped_paths() {
        let sample = "\
22 1 0:26 /@ / rw,relatime shared:1 - btrfs /dev/nvme0n1p2 rw,ssd,compress=zstd
34 22 0:39 / /tmp rw,nosuid,nodev - tmpfs tmpfs rw
45 22 254:0 / /home/alice/My\\040Files rw,relatime - ext4 /dev/mapper/cryptdata rw
50 22 8:17 / /mnt/hdd rw,relatime - ext4 /dev/sdb1 rw
";
        // Btrfs root reports major == 0 but mount source resolves to /dev/nvme0n1p2.
        let btrfs = parse_mountinfo_for_path(sample, "/var/cache/pkg").unwrap();
        assert_eq!(btrfs.major, 0);
        assert_eq!(btrfs.fs_type, "btrfs");
        assert_eq!(btrfs.source, "/dev/nvme0n1p2");

        // tmpfs is immediately treated as fast memory storage.
        let tmp = parse_mountinfo_for_path(sample, "/tmp/extract-job").unwrap();
        assert!(is_memory_fs(&tmp.fs_type));

        // Escaped space (\040) matches longest mount point for LUKS/dm-crypt volume.
        let luks = parse_mountinfo_for_path(sample, "/home/alice/My Files/games").unwrap();
        assert_eq!(luks.major, 254);
        assert_eq!(luks.minor, 0);
        assert_eq!(luks.source, "/dev/mapper/cryptdata");

        // Standard makedev bit layout verification (259:2 for NVMe, 8:17 for sdb1).
        let nvme_dev = ((259u64 & 0xfff) << 8) | (2u64 & 0xff);
        assert_eq!(linux_dev_major(nvme_dev), 259);
        assert_eq!(linux_dev_minor(nvme_dev), 2);
    }

    #[test]
    fn evaluates_sysfs_rotational_across_partitions_ssd_hdd_and_stacked_slaves() {
        let root = tempfile::tempdir().unwrap();

        // 1. NVMe disk + partition (inherits parent queue/rotational == 0).
        let nvme_disk = root.path().join("nvme0n1");
        let nvme_part = nvme_disk.join("nvme0n1p2");
        std::fs::create_dir_all(nvme_disk.join("queue")).unwrap();
        std::fs::create_dir_all(&nvme_part).unwrap();
        std::fs::write(nvme_disk.join("queue").join("rotational"), "0\n").unwrap();
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            is_sysfs_block_non_rotational(&nvme_part, &mut seen, 0),
            Some(true)
        );

        // 2. Spinning HDD (rotational == 1 -> false).
        let hdd_disk = root.path().join("sdb");
        let hdd_part = hdd_disk.join("sdb1");
        std::fs::create_dir_all(hdd_disk.join("queue")).unwrap();
        std::fs::create_dir_all(&hdd_part).unwrap();
        std::fs::write(hdd_disk.join("queue").join("rotational"), "1\n").unwrap();
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            is_sysfs_block_non_rotational(&hdd_part, &mut seen, 0),
            Some(false)
        );

        // 3. Stacked DM/LUKS device backed by SSD leaf -> true; mixed SSD+HDD RAID -> false.
        let dm_ssd = root.path().join("dm-0");
        let dm_ssd_slave = dm_ssd.join("slaves").join("nvme0n1");
        std::fs::create_dir_all(dm_ssd_slave.join("queue")).unwrap();
        std::fs::write(dm_ssd_slave.join("queue").join("rotational"), "0\n").unwrap();
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            is_sysfs_block_non_rotational(&dm_ssd, &mut seen, 0),
            Some(true)
        );

        let dm_mixed = root.path().join("md0");
        let slave_a = dm_mixed.join("slaves").join("nvme0n1");
        let slave_b = dm_mixed.join("slaves").join("sdb");
        std::fs::create_dir_all(slave_a.join("queue")).unwrap();
        std::fs::create_dir_all(slave_b.join("queue")).unwrap();
        std::fs::write(slave_a.join("queue").join("rotational"), "0\n").unwrap();
        std::fs::write(slave_b.join("queue").join("rotational"), "1\n").unwrap();
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            is_sysfs_block_non_rotational(&dm_mixed, &mut seen, 0),
            Some(false)
        );
    }
}
