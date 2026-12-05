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

#[cfg(not(windows))]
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
}
