// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether the screen a window is on shows HDR, and how bright.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raw_window_handle::RawWindowHandle;

use crate::card::lock;

/// How bright an HDR screen is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bright {
    /// Of the white of everything else on that screen, in cd/m² (nits). On Windows the person sets it with a slider.
    pub white: f32,
    /// How many times that the brightest spots can be.
    pub peak: f32,
}

/// The window may have moved to another screen: looked at this often.
const MOVES: Duration = Duration::from_millis(100);
/// Someone may have switched HDR on or off, or moved the slider.
const CHANGES: Duration = Duration::from_millis(500);

/// Asks on a thread of its own, because Windows can take several milliseconds to say.
pub(crate) struct Watch(Arc<Mutex<Option<Bright>>>);

impl Watch {
    pub(crate) fn new(window: RawWindowHandle) -> Watch {
        let now = Arc::new(Mutex::new(None));
        let Some(window) = system::window(window) else {
            return Watch(now); // nowhere else can we tell yet
        };
        let mine = Arc::downgrade(&now);
        let watches = move || {
            let mut asked: Option<(Instant, system::Monitor)> = None;
            let mut asks = system::Asks::default();
            while let Some(now) = mine.upgrade() {
                let on = system::monitor(window);
                if asked.is_none_or(|(at, last)| last != on || at.elapsed() > CHANGES) {
                    *lock(&now) = asks.about(on);
                    asked = Some((Instant::now(), on));
                }
                drop(now);
                std::thread::sleep(MOVES);
            }
        };
        // without it the window stays as on any other screen
        let _ = std::thread::Builder::new()
            .name("watches the screen".into())
            .spawn(watches);
        Watch(now)
    }

    pub(crate) fn now(&self) -> Option<Bright> {
        *lock(&self.0)
    }
}

#[cfg(all(windows, not(test)))]
mod system {
    use raw_window_handle::RawWindowHandle;
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
        GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows::Win32::Foundation::{HWND, LUID};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6};
    use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    use windows::core::Interface;

    use super::Bright;

    /// Handles as plain numbers, for another thread.
    pub type Monitor = isize;

    pub fn window(window: RawWindowHandle) -> Option<isize> {
        match window {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        }
    }

    pub fn monitor(window: isize) -> Monitor {
        // SAFETY: a window that is gone is no harm: it is on no screen then.
        unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONEAREST) }.0 as isize
    }

    /// The screens as they were listed last. Listing them anew takes long, and is only needed when Windows says that something changed.
    #[derive(Default)]
    pub struct Asks {
        listed: Option<(IDXGIFactory1, Vec<DXGI_OUTPUT_DESC1>)>,
    }

    impl Asks {
        pub fn about(&mut self, monitor: Monitor) -> Option<Bright> {
            // SAFETY: plain use of DXGI, by the one thread that has it
            let old = |f: &IDXGIFactory1| !unsafe { f.IsCurrent() }.as_bool();
            if self.listed.as_ref().is_none_or(|(factory, _)| old(factory)) {
                self.listed = listed();
            }
            let (_, screens) = self.listed.as_ref()?;
            says(screens.iter().find(|d| d.Monitor == HMONITOR(monitor as *mut _))?)
        }
    }

    fn says(screen: &DXGI_OUTPUT_DESC1) -> Option<Bright> {
        // the way an HDR screen takes its colors; one with HDR switched off has another
        if screen.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            return None;
        }
        let white = white(&screen.DeviceName).unwrap_or(200.0).clamp(80.0, 1000.0);
        // some screens say nothing, or nonsense
        let most = if (100.0..=10_000.0).contains(&screen.MaxLuminance) {
            screen.MaxLuminance
        } else {
            600.0
        };
        Some(Bright {
            white,
            peak: (most / white).max(1.0),
        })
    }

    fn listed() -> Option<(IDXGIFactory1, Vec<DXGI_OUTPUT_DESC1>)> {
        // SAFETY: plain use of DXGI. An old factory doesn't hear of changes, so each list has its own.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let cards = (0..).map_while(|i| factory.EnumAdapters1(i).ok());
            let screens = cards.flat_map(|card| (0..).map_while(move |i| card.EnumOutputs(i).ok()));
            let all = screens.filter_map(|s| s.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok());
            let all = all.collect();
            Some((factory, all))
        }
    }

    /// What the slider for the brightness of ordinary windows stands at, in cd/m².
    fn white(name: &[u16; 32]) -> Option<f32> {
        // what stands after the end of a name can be anything
        let same = |other: &[u16; 32]| name.split(|c| *c == 0).next() == other.split(|c| *c == 0).next();
        let header = |kind, size: usize, adapter: LUID, id| DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: kind,
            size: size as u32,
            adapterId: adapter,
            id,
        };
        // SAFETY: the lists are as long as Windows is told, and each question starts with its kind and its own size.
        unsafe {
            let (mut paths, mut modes) = (0, 0);
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes)
                .ok()
                .ok()?;
            let mut all = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut rest = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            let asks = QDC_ONLY_ACTIVE_PATHS;
            QueryDisplayConfig(asks, &mut paths, all.as_mut_ptr(), &mut modes, rest.as_mut_ptr(), None)
                .ok()
                .ok()?;
            all.truncate(paths as usize);
            for path in all {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                let (kind, size) = (DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&source));
                source.header = header(kind, size, path.sourceInfo.adapterId, path.sourceInfo.id);
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || !same(&{ source.viewGdiDeviceName }) {
                    continue;
                }
                let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
                let (kind, size) = (DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, size_of_val(&level));
                level.header = header(kind, size, path.targetInfo.adapterId, path.targetInfo.id);
                if DisplayConfigGetDeviceInfo(&mut level.header) == 0 {
                    return Some(level.SDRWhiteLevel as f32 * 80.0 / 1000.0);
                }
            }
            None
        }
    }
}

/// Elsewhere there is no one way to ask.
#[cfg(not(any(windows, test)))]
mod system {
    use raw_window_handle::RawWindowHandle;

    use super::Bright;

    pub type Monitor = isize;

    pub fn window(_: RawWindowHandle) -> Option<isize> {
        None
    }

    pub fn monitor(_: isize) -> Monitor {
        0
    }

    #[derive(Default)]
    pub struct Asks {}

    impl Asks {
        pub fn about(&mut self, _: Monitor) -> Option<Bright> {
            None
        }
    }
}

/// A screen the tests make up.
#[cfg(test)]
pub(crate) mod system {
    use std::sync::Mutex;

    use raw_window_handle::RawWindowHandle;

    use super::Bright;
    use crate::card::lock;

    pub type Monitor = isize;

    pub static SAYS: Mutex<Option<Bright>> = Mutex::new(None);

    pub fn window(_: RawWindowHandle) -> Option<isize> {
        Some(0)
    }

    pub fn monitor(_: isize) -> Monitor {
        0
    }

    #[derive(Default)]
    pub struct Asks {}

    impl Asks {
        pub fn about(&mut self, _: Monitor) -> Option<Bright> {
            *lock(&SAYS)
        }
    }
}
