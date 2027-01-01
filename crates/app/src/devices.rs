// SPDX-License-Identifier: GPL-3.0-or-later
//! Pens, fingers and 3D mice on Windows, which winit leaves out or turns into something else.
//!
//! A pen or a finger is a mouse: Windows itself makes one of it, with the pen's buttons as the right one, when nobody takes
//! the pen's own messages before. How hard a pen presses is read beside that. A 3D mouse is read as it is, without its maker's driver.

use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(windows)]
use std::sync::{Arc, OnceLock};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use orrastra_ui::Pen;
#[cfg(windows)]
use winit::event_loop::{EventLoopBuilder, EventLoopProxy};

/// The mouse is one that Windows made of a pen or a finger.
static TOUCHES: AtomicBool = AtomicBool::new(false);

/// A place a pen came by, in pixels of the window it is over.
#[derive(Clone, Copy, Debug)]
pub struct PenSeen {
    pub at: [f32; 2],
    pub when: Instant,
    pub pen: Pen,
}

/// What pens told and nobody has taken yet. Windows makes a mouse of it that only knows the last place.
static PENS: Mutex<Vec<PenSeen>> = Mutex::new(vec![]);

/// Takes where the pen came by since the last time this was asked.
pub fn pens() -> Vec<PenSeen> {
    std::mem::take(&mut *PENS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Whether the last move came from a pen or a finger. Those are where they are, and can't be put elsewhere.
pub fn touches() -> bool {
    TOUCHES.load(Ordering::Relaxed)
}

/// Whether the mouse is over this window all the same, when Windows says that it left. It says so also when a menu is about to take
/// the keys, as after Alt, and tells nothing more until the mouse moves.
#[cfg(windows)]
pub fn is_over(window: &winit::window::Window) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, WindowFromPoint};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return false;
    };
    let mut at = POINT { x: 0, y: 0 };
    // SAFETY: both only ask, and `at` is there to be written to.
    let under = unsafe { (GetCursorPos(&mut at) != 0).then(|| WindowFromPoint(at)) };
    // the bar and the edges that Windows draws belong to the window too, but are not where we draw
    let (Ok(from), size) = (window.inner_position(), window.inner_size()) else {
        return false;
    };
    let is_in = |x: i32, from: i32, long: u32| (0..long as i32).contains(&(x - from));
    // a finger that was lifted is nowhere
    !touches()
        && under.is_some_and(|w| w as isize == handle.hwnd.get())
        && is_in(at.x, from.x, size.width)
        && is_in(at.y, from.y, size.height)
}

/// Elsewhere a mouse that left has left.
#[cfg(not(windows))]
pub fn is_over(_: &winit::window::Window) -> bool {
    false
}

/// What a 3D mouse says.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))] // read on Windows only
pub enum Puck {
    /// How far its cap is pushed and turned, from -1 to 1: to the right, up, toward the person, then about these.
    Push([f32; 6]),
    /// The command key that stands for its button.
    Key(&'static str),
}

/// What is known of a 3D mouse between two of its reports.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Reports {
    push: [f32; 6],
    down: u32,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Reports {
    /// Reads one report. The first byte says which: 1 how it is pushed, 2 how it is turned (some send both in the first), 3
    /// which buttons are down. X is to the right, Y toward the person and Z down.
    fn read(&mut self, report: &[u8]) -> Vec<Puck> {
        /// As far as a cap goes.
        const MOST: f32 = 350.0;
        const BUTTONS: [(u32, &str); 4] = [(1, "3D Fit"), (2, "3D Top"), (4, "3D Right"), (5, "3D Front")];
        let Some((which, rest)) = report.split_first() else {
            return vec![];
        };
        let axes = |bytes: &[u8]| -> Option<[f32; 3]> {
            let axis = |i: usize| Some(i16::from_le_bytes([*bytes.get(2 * i)?, *bytes.get(2 * i + 1)?]));
            let [x, y, z] = [axis(0)?, axis(1)?, axis(2)?].map(|v| (f32::from(v) / MOST).clamp(-1.0, 1.0));
            Some([x, -z, y])
        };
        match which {
            1 | 2 => {
                let first = 3 * (usize::from(*which) - 1);
                for (at, bytes) in [
                    (first, rest),
                    (3, rest.get(6..).filter(|_| first == 0).unwrap_or_default()),
                ] {
                    if let Some(axes) = axes(bytes) {
                        self.push[at..at + 3].copy_from_slice(&axes);
                    }
                }
                vec![Puck::Push(self.push)]
            }
            3 => {
                let mut bits = [0; 4];
                rest.iter().zip(&mut bits).for_each(|(from, to)| *to = *from);
                let down = u32::from_le_bytes(bits);
                let new = down & !std::mem::replace(&mut self.down, down);
                let pressed = BUTTONS.iter().filter(|(bit, _)| new & 1 << bit != 0);
                pressed.map(|(_, key)| Puck::Key(key)).collect()
            }
            _ => vec![],
        }
    }
}

/// Reads what winit doesn't, from the messages Windows has for our windows.
#[cfg(windows)]
pub fn listen(events: &mut EventLoopBuilder<crate::What>) -> Arc<OnceLock<EventLoopProxy<crate::What>>> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, GetMessageExtraInfo, MSG, WM_INPUT, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_POINTERDOWN, WM_POINTERUP,
        WM_POINTERUPDATE,
    };
    use winit::platform::windows::EventLoopBuilderExtWindows;
    let to = Arc::new(OnceLock::<EventLoopProxy<crate::What>>::new());
    let (tell, mut reports) = (to.clone(), Reports::default());
    events.with_msg_hook(move |message| {
        // SAFETY: winit gives a pointer to the message it just took, which stays there during this call.
        let message = unsafe { &*message.cast::<MSG>() };
        match message.message {
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP => {
                if message.message != WM_POINTERUP {
                    // a pen that is lifted presses no more, and the stroke ends as it was
                    let seen = pen(message.hwnd, (message.wParam & 0xffff) as u32);
                    let mut all = PENS.lock().unwrap_or_else(PoisonError::into_inner);
                    // nobody takes them while no window of ours listens
                    let too_many = (all.len() + seen.len()).saturating_sub(10_000).min(all.len());
                    all.drain(..too_many);
                    all.extend(seen);
                }
                // SAFETY: the message as Windows gave it to this thread, handed back to Windows, which sends the mouse for it.
                unsafe { DefWindowProcW(message.hwnd, message.message, message.wParam, message.lParam) };
                true
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN => {
                // SAFETY: it only asks about the message this thread took last.
                let from = unsafe { GetMessageExtraInfo() } as u32;
                TOUCHES.store(from & 0xffff_ff00 == 0xff51_5700, Ordering::Relaxed); // as Windows marks them
                false
            }
            WM_INPUT => {
                for said in raw(message.lParam).iter().flat_map(|r| reports.read(r)) {
                    if let Some(to) = tell.get() {
                        let _ = to.send_event(crate::What::Puck(said)); // fails only when the window is gone
                    }
                }
                false
            }
            _ => false,
        }
    });
    to
}

/// Where the pen of the message that was just taken came by since the one before, the oldest first. Nothing for a finger.
#[cfg(windows)]
fn pen(window: windows_sys::Win32::Foundation::HWND, id: u32) -> Vec<PenSeen> {
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::Input::Pointer::{GetPointerPenInfoHistory, POINTER_PEN_INFO};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, PEN_MASK_ROTATION, PEN_MASK_TILT_X, PEN_MASK_TILT_Y,
    };
    /// More than a pen says between two messages.
    const MOST: usize = 256;
    let mut all = vec![POINTER_PEN_INFO::default(); MOST];
    let mut many = MOST as u32;
    // SAFETY: there is room for as many as are asked for. It fails for what is no pen.
    if unsafe { GetPointerPenInfoHistory(id, &mut many, all.as_mut_ptr()) } == 0 {
        return vec![];
    }
    all.truncate(many as usize); // `many` can be more than there was room for
    let Some(last) = all.first().map(|i| i.pointerInfo.dwTime) else {
        return vec![];
    };
    let now = Instant::now();
    let seen = all.iter().rev().map(|info| {
        let mut at = info.pointerInfo.ptPixelLocation;
        // SAFETY: the window the message was for, and a point of our own.
        unsafe { ScreenToClient(window, &mut at) };
        let has = |mask: u32, x: f32| if info.penMask & mask != 0 { x } else { 0.0 };
        let before = std::time::Duration::from_millis(u64::from(last.wrapping_sub(info.pointerInfo.dwTime)));
        PenSeen {
            at: [at.x as f32, at.y as f32],
            when: now.checked_sub(before).unwrap_or(now),
            pen: Pen {
                pressure: if info.penMask & PEN_MASK_PRESSURE != 0 {
                    (info.pressure as f32 / 1024.0).min(1.0)
                } else {
                    1.0
                },
                tilt: [
                    has(PEN_MASK_TILT_X, info.tiltX as f32),
                    has(PEN_MASK_TILT_Y, -info.tiltY as f32),
                ],
                turn: has(PEN_MASK_ROTATION, -(info.rotation as f32)),
                flipped: info.penFlags & (PEN_FLAG_INVERTED | PEN_FLAG_ERASER) != 0,
            },
        }
    });
    seen.collect()
}

/// The reports in a message of a device that is neither a mouse nor a keyboard.
#[cfg(windows)]
fn raw(message: isize) -> Vec<Vec<u8>> {
    use windows_sys::Win32::UI::Input::{GetRawInputData, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEHID};
    let head = size_of::<RAWINPUTHEADER>() as u32;
    let mut size = 0;
    // SAFETY: without a place to write to it only says how much there is.
    unsafe { GetRawInputData(message as _, RID_INPUT, std::ptr::null_mut(), &mut size, head) };
    if (size as usize) < size_of::<RAWINPUTHEADER>() + 8 {
        return vec![];
    }
    // as much as a whole RAWINPUT at least, and where one may be
    let mut all = vec![0u64; (size as usize).max(size_of::<RAWINPUT>()).div_ceil(8)];
    // SAFETY: there is room for `size` bytes.
    let got = unsafe { GetRawInputData(message as _, RID_INPUT, all.as_mut_ptr().cast(), &mut size, head) };
    if got == u32::MAX {
        return vec![];
    }
    // SAFETY: `all` is large enough for a RAWINPUT, lies where one may, and was zeroed before Windows wrote to it. Which of its
    // three kinds of data it holds is asked first.
    let (long, many, start) = unsafe {
        let input = &*all.as_ptr().cast::<RAWINPUT>();
        if input.header.dwType != RIM_TYPEHID {
            return vec![];
        }
        let hid = &input.data.hid;
        let start = (&raw const hid.bRawData).cast::<u8>().offset_from(all.as_ptr().cast());
        (hid.dwSizeHid as usize, hid.dwCount as usize, start as usize)
    };
    let bytes: &[u8] = bytemuck::cast_slice(&all);
    let reports = bytes.get(start..).unwrap_or_default();
    let reports = &reports[..reports.len().min(long.saturating_mul(many))];
    reports.chunks_exact(long.max(1)).map(<[u8]>::to_vec).collect()
}

/// What Windows calls our window.
#[cfg(windows)]
pub fn handle(window: &winit::window::Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
        _ => None,
    }
}

/// Has Windows treat the pen and the fingers as quick as a mouse in this window, and bring what a 3D mouse says to it.
#[cfg(windows)]
pub fn open(window: &winit::window::Window) {
    use windows_sys::Win32::UI::Input::Touch::UnregisterTouchWindow;
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    use windows_sys::Win32::UI::WindowsAndMessaging::SetPropW;
    /// No wait for a press that is held, no rings around the tip, and no flicks.
    const PLAIN_PEN: usize = 0x1 | 0x8 | 0x10 | 0x10000;
    let Some(window) = handle(window) else { return };
    let puck = RAWINPUTDEVICE {
        usUsagePage: 1, // things on a desk
        usUsage: 8,     // that have many axes
        dwFlags: 0,
        hwndTarget: std::ptr::null_mut(), // whichever of our windows has the keyboard
    };
    let name: Vec<u16> = "MicrosoftTabletPenServiceProperty\0".encode_utf16().collect();
    // SAFETY: our own window, which is open; the name ends with 0, and the one device is as long as is said. Each that fails
    // leaves its device as it was.
    unsafe {
        SetPropW(window, name.as_ptr(), PLAIN_PEN as _);
        UnregisterTouchWindow(window); // so fingers slide and zoom, as winit would not have it
        RegisterRawInputDevices(&puck, 1, size_of::<RAWINPUTDEVICE>() as u32);
    }
}

/// Reports as such mice send them: pushing in one, turning in another, or both in one.
#[test]
fn a_3d_mouse_is_read() {
    let mut reports = Reports::default();
    // 350 to the right, 175 away from the person, and pulled up by 350
    let said = reports.read(&[1, 0x5e, 1, 0x51, 0xff, 0xa2, 0xfe]);
    assert_eq!(said, [Puck::Push([1.0, 1.0, -0.5, 0.0, 0.0, 0.0])]);
    let said = reports.read(&[2, 0, 0, 0, 0, 0x5e, 1]);
    assert_eq!(said, [Puck::Push([1.0, 1.0, -0.5, 0.0, -1.0, 0.0])]);
    let said = reports.read(&[1, 0, 0, 0, 0, 0, 0, 0x5e, 1, 0, 0, 0, 0]);
    assert_eq!(said, [Puck::Push([0.0, 0.0, 0.0, 1.0, 0.0, 0.0])]);
    assert_eq!(reports.read(&[3, 2, 0]), [Puck::Key("3D Fit")]);
    assert_eq!(reports.read(&[3, 2, 0]), [], "it is still down");
    assert_eq!(
        reports.read(&[1, 0]),
        [Puck::Push([0.0, 0.0, 0.0, 1.0, 0.0, 0.0])],
        "cut short"
    );
    assert_eq!(reports.read(&[]), []);
}

/// Windows itself moves a pen over a window of ours: how hard it presses comes with the mouse that is made of it.
#[cfg(windows)]
#[test]
fn windows_tells_of_a_pen() {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Controls::{
        CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO,
    };
    use windows_sys::Win32::UI::Input::Pointer::{
        InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP,
        POINTER_FLAG_UPDATE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{PEN_MASK_PRESSURE, PT_PEN};
    use winit::event::WindowEvent;
    use winit::platform::pump_events::EventLoopExtPumpEvents;
    use winit::platform::windows::EventLoopBuilderExtWindows;

    let mut events = winit::event_loop::EventLoop::with_user_event();
    events.with_any_thread(true);
    listen(&mut events);
    let mut events = events.build().unwrap();
    struct App {
        window: Option<winit::window::Window>,
        /// For each move of the mouse, whether it was known to come from a pen.
        moved: Vec<bool>,
    }
    impl winit::application::ApplicationHandler<crate::What> for App {
        fn resumed(&mut self, on: &winit::event_loop::ActiveEventLoop) {
            let place = winit::dpi::PhysicalPosition::new(100, 100);
            let looks = winit::window::Window::default_attributes().with_position(place);
            let looks = looks.with_window_level(winit::window::WindowLevel::AlwaysOnTop);
            let window = on.create_window(looks).unwrap();
            open(&window);
            self.window = Some(window);
        }
        fn window_event(
            &mut self,
            _: &winit::event_loop::ActiveEventLoop,
            _: winit::window::WindowId,
            event: WindowEvent,
        ) {
            if matches!(event, WindowEvent::CursorMoved { .. }) {
                self.moved.push(touches());
            }
        }
    }
    let mut app = App {
        window: None,
        moved: vec![],
    };
    let mut pump = |app: &mut App| {
        for _ in 0..10 {
            events.pump_app_events(Some(std::time::Duration::from_millis(10)), app);
        }
    };
    pump(&mut app);
    let corner = app.window.as_ref().unwrap().inner_position().unwrap();
    // SAFETY: a pen of our own, which is given back at the end.
    let device = unsafe { CreateSyntheticPointerDevice(PT_PEN, 1, POINTER_FEEDBACK_NONE) };
    assert!(!device.is_null());
    pens();
    let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT;
    for (x, pressure, flags) in [
        (50, 256, POINTER_FLAG_DOWN | touching),
        (60, 512, POINTER_FLAG_UPDATE | touching),
        (70, 0, POINTER_FLAG_UP),
    ] {
        let mut info = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            ..Default::default()
        };
        // SAFETY: the pen is the one of these that the type says it is.
        let pen = unsafe { &mut info.Anonymous.penInfo };
        pen.pointerInfo.pointerType = PT_PEN;
        pen.pointerInfo.pointerFlags = flags;
        pen.pointerInfo.ptPixelLocation = POINT {
            x: corner.x + x,
            y: corner.y + 40,
        };
        (pen.penMask, pen.pressure) = (PEN_MASK_PRESSURE, pressure);
        // SAFETY: one pen, as is said.
        let went = unsafe { InjectSyntheticPointerInput(device, &info, 1) };
        assert!(went != 0, "{}", std::io::Error::last_os_error());
        pump(&mut app);
    }
    // SAFETY: nothing uses it any more.
    unsafe { DestroySyntheticPointerDevice(device) };
    let mut seen: Vec<_> = pens().iter().map(|s| (s.at, s.pen.pressure)).collect();
    seen.dedup();
    assert_eq!(seen, [([50.0, 40.0], 0.25), ([60.0, 40.0], 0.5)]);
    assert!(app.moved.contains(&true), "no mouse was made of it: {:?}", app.moved);
}
