// SPDX-License-Identifier: GPL-3.0-or-later
//! How busy the PC is: processor, graphics card, memory and disk, of all programs and of Orrastra alone.

use std::time::Instant;

/// Between two looks. What the system doesn't say is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// Percent of all processors together, of everything that runs and of Orrastra. Python for scripts is only in the first.
    pub processor: f32,
    pub processor_ours: f32,
    /// Percent of the busiest part of the card that draws.
    pub card: Option<f32>,
    pub card_ours: Option<f32>,
    /// Bytes: what Orrastra holds, and what the PC has left.
    pub memory: u64,
    pub memory_free: u64,
    pub card_memory: Option<u64>,
    pub card_memory_ours: Option<u64>,
    /// Bytes Orrastra read and wrote in a second.
    pub read: u64,
    pub written: u64,
}

/// What the system counts, all from some moment on.
#[derive(Clone, Copy, Default)]
struct Counts {
    /// Processor time: all there was, what of it was used, and by us. In one unit.
    all: u64,
    used: u64,
    ours: u64,
    read: u64,
    written: u64,
    memory: u64,
    memory_free: u64,
}

pub(super) struct Gauges {
    last: (Instant, Counts),
    card: system::Cards,
}

impl Gauges {
    pub fn new() -> Gauges {
        Gauges {
            last: (Instant::now(), system::counts()),
            card: system::Cards::open(),
        }
    }

    /// The load since the last look. `card` is how Windows calls the one that draws.
    pub fn look(&mut self, card: Option<[u8; 8]>) -> Load {
        let (now, counts) = (Instant::now(), system::counts());
        let (then, last) = std::mem::replace(&mut self.last, (now, counts));
        let all = counts.all.saturating_sub(last.all).max(1) as f32;
        let percent = |now: u64, last: u64| (now.saturating_sub(last) as f32 / all * 100.0).min(100.0);
        let seconds = (now - then).as_secs_f64().max(0.001);
        let each = |now: u64, last: u64| (now.saturating_sub(last) as f64 / seconds) as u64;
        Load {
            processor: percent(counts.used, last.used),
            processor_ours: percent(counts.ours, last.ours),
            memory: counts.memory,
            memory_free: counts.memory_free,
            read: each(counts.read, last.read),
            written: each(counts.written, last.written),
            ..self.card.look(card)
        }
    }
}

/// The time of day here: year, month, day, hour, minute, second.
pub(crate) fn clock() -> [u32; 6] {
    system::clock()
}

/// What Windows' counters of graphics cards say, by their names: `pid_12_luid_0x00000000_0x0000C3A1_phys_0_eng_0_engtype_3D`.
#[cfg_attr(not(windows), allow(dead_code))]
mod names {
    use std::collections::HashMap;

    use super::Load;

    /// How a card is called in them.
    pub fn of_card(luid: [u8; 8]) -> String {
        let [low, high] = [0, 4].map(|i| u32::from_le_bytes(std::array::from_fn(|n| luid[i + n])));
        format!("luid_0x{high:08x}_0x{low:08x}_")
    }

    /// `engines`: how busy each program keeps each part of each card. `held`: the memory each program has there, and `all`: that
    /// of each card. Without a card named, the one we use most.
    pub fn read(
        engines: &[(String, f64)],
        held: &[(String, f64)],
        all: &[(String, f64)],
        me: u32,
        card: Option<[u8; 8]>,
    ) -> Load {
        let mine = format!("pid_{me}_");
        let of = |name: &str| {
            let name = name.to_lowercase();
            let from = name.find("luid_")?;
            let card = name[from..].splitn(4, '_').take(3).collect::<Vec<_>>().join("_") + "_";
            Some((name.starts_with(&mine), card, name[from..].to_owned()))
        };
        let most = held.iter().filter_map(|(name, much)| Some((of(name)?, much)));
        let most = most.filter(|(n, _)| n.0).max_by(|a, b| a.1.total_cmp(b.1));
        let Some(card) = card.map(of_card).or(most.map(|(n, _)| n.1)) else {
            return Load::default();
        };
        let mut parts: HashMap<String, [f64; 2]> = HashMap::new();
        for (name, much) in engines {
            if let Some((ours, _, part)) = of(name).filter(|n| n.1 == card) {
                let busy = parts.entry(part).or_default();
                busy[0] += much;
                busy[1] += if ours { *much } else { 0.0 };
            }
        }
        let busiest = |i: usize| {
            parts
                .values()
                .map(|p| p[i])
                .reduce(f64::max)
                .map(|p| p.min(100.0) as f32)
        };
        let sum = |all: &[(String, f64)], ours: bool| {
            let its = all.iter().filter_map(|(name, much)| Some((of(name)?, much)));
            let its = its.filter(|(n, _)| n.1 == card && (n.0 || !ours));
            its.map(|(_, much)| *much as u64).reduce(|a, b| a + b)
        };
        Load {
            card: busiest(0),
            card_ours: busiest(1),
            card_memory: sum(all, false),
            card_memory_ours: sum(held, true),
            ..Load::default()
        }
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
        PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, IO_COUNTERS,
    };

    use super::{Counts, Load, names};

    fn long(time: FILETIME) -> u64 {
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
    }

    pub fn counts() -> Counts {
        let mut t = [FILETIME::default(); 3];
        let mut p = [FILETIME::default(); 4];
        let mut io = IO_COUNTERS::default();
        let mut held = PROCESS_MEMORY_COUNTERS::default();
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        let [idle, kernel, user] = &mut t;
        let [began, ended, our_kernel, our_user] = &mut p;
        // SAFETY: each call writes one value of the type it asks for into each place, which is ours. The handle of this process
        // is always good. A call that fails leaves zeros, or what was there.
        unsafe {
            let me = GetCurrentProcess();
            GetSystemTimes(idle, kernel, user);
            GetProcessTimes(me, began, ended, our_kernel, our_user);
            GetProcessIoCounters(me, &mut io);
            K32GetProcessMemoryInfo(me, &mut held, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
            GlobalMemoryStatusEx(&mut memory);
        }
        let all = long(*kernel) + long(*user); // the first has the idle time in it
        Counts {
            all,
            used: all.saturating_sub(long(*idle)),
            ours: long(*our_kernel) + long(*our_user),
            read: io.ReadTransferCount,
            written: io.WriteTransferCount,
            memory: held.WorkingSetSize as u64,
            memory_free: memory.ullAvailPhys,
        }
    }

    pub fn clock() -> [u32; 6] {
        let mut now = SYSTEMTIME::default();
        // SAFETY: it writes one value there.
        unsafe { GetLocalTime(&mut now) };
        [now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond].map(u32::from)
    }

    /// Windows' own counters of graphics cards, which its Task Manager shows too, whoever made the card.
    pub struct Cards(Option<Query>);

    struct Query {
        query: PDH_HQUERY,
        counters: [PDH_HCOUNTER; 3],
    }

    impl Cards {
        pub fn open() -> Cards {
            Cards(Query::open())
        }

        pub fn look(&mut self, card: Option<[u8; 8]>) -> Load {
            let Some([engines, held, all]) = self.0.as_ref().and_then(Query::look) else {
                return Load::default();
            };
            names::read(&engines, &held, &all, std::process::id(), card)
        }
    }

    impl Query {
        fn open() -> Option<Query> {
            let mut query = std::ptr::null_mut();
            // SAFETY: it writes one handle there. No name means the counters of this PC as they are now.
            if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
                return None;
            }
            let mut all = Query {
                query,
                counters: [std::ptr::null_mut(); 3],
            };
            let paths = [
                r"\GPU Engine(*)\Utilization Percentage",
                r"\GPU Process Memory(*)\Dedicated Usage",
                r"\GPU Adapter Memory(*)\Dedicated Usage",
            ];
            for (path, counter) in paths.iter().zip(&mut all.counters) {
                let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
                // SAFETY: the query is open, the path ends in a 0 and outlives the call, which writes one handle.
                if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, counter) } != 0 {
                    return None; // a PC without a card, or without its counters
                }
            }
            // SAFETY: the query is open. Load needs two looks: this is the first.
            unsafe { PdhCollectQueryData(query) };
            Some(all)
        }

        fn look(&self) -> Option<[Vec<(String, f64)>; 3]> {
            // SAFETY: the query is open.
            (unsafe { PdhCollectQueryData(self.query) } == 0).then(|| self.counters.map(values))
        }
    }

    /// What a counter says of everything it counts.
    fn values(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: with no room given, it only writes how much it needs.
        unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, std::ptr::null_mut()) };
        let one = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut room = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(one)];
        if room.is_empty() {
            return vec![];
        }
        bytes = (room.len() * one) as u32;
        // SAFETY: `room` has as many bytes as it is told.
        if unsafe { PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, room.as_mut_ptr()) }
            != 0
        {
            return vec![];
        }
        let read = |item: &PDH_FMT_COUNTERVALUE_ITEM_W| {
            if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                return None; // has no value yet
            }
            // SAFETY: the name lies in `room`, ends in a 0, and `room` is still there.
            let name = unsafe {
                let long = (0..).take_while(|i| *item.szName.add(*i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, long))
            };
            // SAFETY: a number of this kind was asked for.
            Some((name, unsafe { item.FmtValue.Anonymous.doubleValue }))
        };
        room.iter().take(count as usize).filter_map(read).collect()
    }

    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: it is open, and nobody uses it or its counters after this.
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

/// Linux has no counters for all cards alike, so the card's load is only known on Windows, which Orrastra is made for first.
#[cfg(unix)]
mod system {
    use std::fs::read_to_string;

    use super::{Counts, Load};

    pub fn counts() -> Counts {
        read().unwrap_or_default()
    }

    fn read() -> Option<Counts> {
        let numbers = |text: &str| -> Vec<u64> { text.split_whitespace().filter_map(|n| n.parse().ok()).collect() };
        let whole = read_to_string("/proc/stat").ok()?;
        let whole = numbers(whole.lines().next()?);
        let all: u64 = whole.iter().take(8).sum();
        let own = read_to_string("/proc/self/stat").ok()?;
        let own: Vec<&str> = own.rsplit_once(')')?.1.split_whitespace().collect(); // some are below 0
        let own = |i: usize| own.get(i)?.parse::<u64>().ok();
        let line = |file: &str, name: &str| {
            let all = read_to_string(file).ok()?;
            numbers(all.lines().find_map(|l| l.strip_prefix(name))?)
                .first()
                .copied()
        };
        Some(Counts {
            all,
            used: all - whole.get(3)? - whole.get(4)?,
            ours: own(11)? + own(12)?,
            read: line("/proc/self/io", "read_bytes:").unwrap_or(0),
            written: line("/proc/self/io", "write_bytes:").unwrap_or(0),
            memory: line("/proc/self/status", "VmRSS:")? << 10,
            memory_free: line("/proc/meminfo", "MemAvailable:")? << 10,
        })
    }

    pub fn clock() -> [u32; 6] {
        let mut now = std::mem::MaybeUninit::<libc::tm>::zeroed();
        // SAFETY: it reads the time and writes one `tm`, for which zeros are a value too.
        let now = unsafe {
            let time = libc::time(std::ptr::null_mut());
            libc::localtime_r(&time, now.as_mut_ptr());
            now.assume_init()
        };
        let [year, month] = [now.tm_year + 1900, now.tm_mon + 1];
        [year, month, now.tm_mday, now.tm_hour, now.tm_min, now.tm_sec].map(|n| n as u32)
    }

    pub struct Cards;

    impl Cards {
        pub fn open() -> Cards {
            Cards
        }

        pub fn look(&mut self, _: Option<[u8; 8]>) -> Load {
            Load::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_busy_thread_and_its_memory_are_seen() {
        let mut gauges = Gauges::new();
        let held = std::hint::black_box(vec![1u8; 200 << 20]);
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            std::hint::spin_loop();
        }
        let load = gauges.look(None);
        let one = 100.0 / std::thread::available_parallelism().unwrap().get() as f32;
        // a machine that is short of processors may not give the thread all of one
        assert!(load.processor_ours > one * 0.3, "{load:?}");
        assert!(load.processor >= load.processor_ours * 0.8, "{load:?}");
        assert!(load.memory > held.len() as u64 && load.memory_free > 0, "{load:?}");
    }

    #[test]
    fn windows_names_of_cards_are_read() {
        let list = |all: &[(&str, f64)]| all.iter().map(|(n, v)| (n.to_string(), *v)).collect::<Vec<_>>();
        let engines = list(&[
            ("pid_7_luid_0x00000000_0x0000C3A1_phys_0_eng_0_engtype_3D", 40.0),
            ("pid_7_luid_0x00000000_0x0000C3A1_phys_0_eng_3_engtype_Copy", 5.0),
            ("pid_77_luid_0x00000000_0x0000C3A1_phys_0_eng_0_engtype_3D", 30.0),
            ("pid_77_luid_0x00000000_0x0000FFFF_phys_0_eng_0_engtype_3D", 99.0),
        ]);
        let held = list(&[
            ("pid_7_luid_0x00000000_0x0000C3A1_phys_0", 500.0),
            ("pid_7_luid_0x00000000_0x0000FFFF_phys_0", 1.0),
            ("pid_77_luid_0x00000000_0x0000C3A1_phys_0", 900.0),
        ]);
        let all = list(&[
            ("luid_0x00000000_0x0000C3A1_phys_0", 1500.0),
            ("luid_0x00000000_0x0000FFFF_phys_0", 20.0),
        ]);
        let wanted = Load {
            card: Some(70.0),
            card_ours: Some(40.0),
            card_memory: Some(1500),
            card_memory_ours: Some(500),
            ..Load::default()
        };
        assert_eq!(names::read(&engines, &held, &all, 7, None), wanted);
        let card = [0xa1, 0xc3, 0, 0, 0, 0, 0, 0];
        assert_eq!(names::read(&engines, &held, &all, 7, Some(card)), wanted);
    }
}
