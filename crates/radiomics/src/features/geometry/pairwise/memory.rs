//! Memory for the three large FFT buffers. Leave room for the prepared image,
//! per-thread scratch and other applications. Recheck availability for each ROI.

use crate::features::geometry::pairwise::BYTES_PER_POINT;

pub(super) fn budget() -> usize {
    if let Some(bytes) = std::env::var("RUSTRADIOMICS_FFT_MIB")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .and_then(|mib| mib.checked_mul(1 << 20))
    {
        return bytes;
    }
    // When memory information is unavailable, retain the old FFT workspace bound.
    available().map_or((1 << 25) * BYTES_PER_POINT, |bytes| bytes / 2)
}

#[cfg(target_os = "linux")]
fn available() -> Option<usize> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let free = info
        .lines()
        .find(|line| line.starts_with("MemAvailable:"))?
        .split_whitespace()
        .nth(1)?
        .parse::<usize>()
        .ok()?
        .checked_mul(1024)?;
    // A container may have substantially less headroom than the host.
    let read = |path| {
        std::fs::read_to_string(path)
            .ok()?
            .trim()
            .parse::<usize>()
            .ok()
    };
    match (
        read("/sys/fs/cgroup/memory.max"),
        read("/sys/fs/cgroup/memory.current"),
    ) {
        (Some(limit), Some(used)) => Some(free.min(limit.saturating_sub(used))),
        _ => Some(free),
    }
}

#[cfg(windows)]
fn available() -> Option<usize> {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    #[allow(unsafe_code)]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    let mut status = MemoryStatusEx {
        length: size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    // SAFETY: the caller-owned MEMORYSTATUSEX has C layout, dwLength set and
    // writable storage for the entire synchronous call. No pointer is retained.
    #[allow(unsafe_code)]
    let success = unsafe { GlobalMemoryStatusEx(&mut status) };
    (success != 0).then(|| status.avail_phys.min(status.avail_page_file) as usize)
}

#[cfg(target_os = "macos")]
fn available() -> Option<usize> {
    crate::numerics::runtime::macos_physical_memory_bytes().map(|bytes| bytes / 2)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn available() -> Option<usize> {
    None
}
