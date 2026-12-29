//! Staying out of the way: low CPU, disk priority for the whole process, few
//! processors, and a duty cycle while the computer is busy.
//!
//! Windows' background mode (PROCESS_MODE_BACKGROUND_BEGIN) is not used: it
//! also limits the process to 32 MB of memory, which stalls a large backup.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicU8 = AtomicU8::new(0);

/// From here on this process takes only what others leave.
pub fn begin() {
    if ON.swap(true, Relaxed) {
        return;
    }
    os::lower();
    std::thread::spawn(|| {
        let mut before = os::cpu_times();
        loop {
            std::thread::sleep(Duration::from_secs(2));
            let now = os::cpu_times();
            if let (Some((idle0, all0)), Some((idle1, all1))) = (before, now) {
                let all = all1.saturating_sub(all0).max(1);
                BUSY.store(100 - (idle1.saturating_sub(idle0) * 100 / all).min(100) as u8, Relaxed);
            }
            before = now;
        }
    });
}

/// Called after each block read: on a busy computer the pause is longer than the work.
pub fn breathe(spent: Duration) {
    if !ON.load(Relaxed) {
        return;
    }
    let times = match BUSY.load(Relaxed) {
        0..=69 => return,
        70..=84 => 1,
        _ => 4,
    };
    std::thread::sleep((spent * times).clamp(Duration::from_millis(5), Duration::from_millis(400)));
}

#[cfg(windows)]
mod os {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask, GetSystemTimes, SetPriorityClass, SetProcessAffinityMask, IDLE_PRIORITY_CLASS};

    #[link(name = "ntdll")]
    extern "system" {
        fn NtSetInformationProcess(process: *mut core::ffi::c_void, class: u32, info: *const core::ffi::c_void, len: u32) -> i32;
    }
    const PROCESS_IO_PRIORITY: u32 = 33;

    pub fn lower() {
        // SAFETY: plain calls on this process's own pseudo handle
        unsafe {
            let me = GetCurrentProcess();
            SetPriorityClass(me, IDLE_PRIORITY_CLASS);
            let very_low: u32 = 0;
            NtSetInformationProcess(me, PROCESS_IO_PRIORITY, (&raw const very_low).cast(), 4);
            let (mut mine, mut all) = (0usize, 0usize);
            if GetProcessAffinityMask(me, &mut mine, &mut all) != 0 {
                let want = (mine.count_ones() / 4).max(2);
                let mut left = mine;
                let mut mask = 0usize;
                // the highest ones: programs start on the lowest
                for bit in (0..usize::BITS).rev().map(|b| 1usize << b) {
                    if left & bit != 0 && mask.count_ones() < want {
                        mask |= bit;
                        left &= !bit;
                    }
                }
                if mask != 0 {
                    SetProcessAffinityMask(me, mask);
                }
            }
        }
    }

    /// (idle, all) in 100 ns
    pub fn cpu_times() -> Option<(u64, u64)> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        // SAFETY: three valid out pointers
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // kernel time contains idle time
        Some((n(idle), n(kernel) + n(user)))
    }
}

#[cfg(unix)]
mod os {
    pub fn lower() {
        // SAFETY: plain calls on this process
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            #[cfg(target_os = "linux")]
            {
                // ioprio_set(IOPRIO_WHO_PROCESS, all threads started later inherit it, IOPRIO_CLASS_IDLE)
                libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
            }
            #[cfg(target_os = "macos")]
            libc::setpriority(libc::PRIO_DARWIN_PROCESS, 0, libc::PRIO_DARWIN_BG);
        }
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        // Linux only; elsewhere the low priority alone has to do
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let v: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
        (v.len() >= 5).then(|| (v[3] + v[4], v.iter().sum()))
    }
}
