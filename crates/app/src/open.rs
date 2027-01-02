// SPDX-License-Identifier: GPL-3.0-or-later
//! One window on the desktop: the main one, or one beside it that has panels of its own.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_core::{Clocks, Desk, Folders};
use orrastra_gpu::{Card, Checker, Image, Painter, Place, Screen, Work};
use orrastra_ui::accesskit::TreeUpdate;
use orrastra_ui::{Cursor, Event, Rect, Theme, rect};
use orrastra_window::{Cards, Inner, Pen, Picture, Spot};
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::monitor::MonitorHandle;
use winit::window::{CursorIcon, Window, WindowAttributes};

use crate::hands::Hands;
use crate::outside::Clipboard;
use crate::play::{Player, With};
use crate::screen::Eyedropper;
use crate::{What, lost, outside, registry, screen};

/// A 4K screen.
const TARGET: PhysicalSize<u32> = PhysicalSize::new(3840, 2160);

/// How long after Windows said wrongly that the mouse left it is looked for again.
const LOOKS: Duration = Duration::from_millis(200);

/// What all windows share.
pub struct Shared {
    pub to: EventLoopProxy<What>,
    pub inside: orrastra_window::Window,
    pub checker: Checker,
    /// It belongs to the main window, and is there with it.
    pub clipboard: Option<Clipboard>,
    /// The window that asked for what was copied.
    pub pastes: u32,
    /// How fast the main window is.
    pub clocks: Clocks,
    pub measured: Instant,
    pub began: Instant,
    pub asks_file: bool,
    /// The card of the main window, and which others there are.
    pub cards: Cards,
    pub player: Option<Player>,
    pub trial_failed: bool,
}

pub struct Open {
    pub number: u32,
    pub window: Arc<Window>,
    /// None while its card is still being opened, on another thread. Nothing is seen of the window until then.
    painter: Option<Painter<Picture>>,
    access: accesskit_winit::Adapter,
    pub hands: Hands,
    /// While a color is taken from the screen.
    eyedropper: Option<Eyedropper>,
    /// Something happened that the last picture does not show.
    pub stale: bool,
    /// More than the mouse moved: other windows may have to show something else too.
    pub acts: bool,
    /// Make a picture then, though nothing happens.
    pub again: Option<Instant>,
    /// Windows says that the mouse left, and it is still over the window: look again then.
    pub looks: Option<Instant>,
    /// The window went somewhere else, or has another size.
    pub moves: bool,
    /// There is no graphics card right now, so no picture and no question can be shown.
    pub waits: bool,
    typing: bool,
    title: String,
    cursor: Cursor,
    theme: Option<Theme>,
    /// Nothing was drawn yet, and it is as dark or light as its pictures will be.
    blank: bool,
    /// How many pixels a point had in the last picture.
    scale: f32,
}

/// A screen as a [`Spot`] sees it.
fn screen(monitor: &MonitorHandle) -> (Rect, f32) {
    let (at, size) = (monitor.position(), monitor.size());
    let area = rect(at.x as f32, at.y as f32, size.width as f32, size.height as f32);
    (area, monitor.scale_factor() as f32)
}

fn attributes(events: &ActiveEventLoop, number: u32, spot: Spot, trial: bool) -> WindowAttributes {
    let look = Window::default_attributes().with_title("Orrastra").with_visible(false); // a screen reader has to know it before it is seen
    // tests/killed.rs asks for the versions, and not for how fast it is
    if trial && std::env::var_os("ORRASTRA_TELL_VERSIONS").is_none() {
        // the screen we aim at, also on a PC with a smaller one: Windows lets a window be that large when its most is
        return look.with_inner_size(TARGET).with_max_inner_size(TARGET);
    }
    let first = events.primary_monitor();
    let others = events.available_monitors().filter(|m| Some(m) != first.as_ref());
    let screens: Vec<_> = first.iter().cloned().chain(others).map(|m| screen(&m)).collect();
    let spot = spot.on(&screens);
    let least = if number == 0 { [640, 400] } else { [240, 200] };
    let look = look
        .with_min_inner_size(LogicalSize::new(least[0], least[1]))
        .with_inner_size(LogicalSize::new(spot.size[0], spot.size[1]))
        .with_maximized(spot.maximized);
    match spot.at {
        Some([x, y]) => look.with_position(PhysicalPosition::new(x, y)),
        None => look,
    }
}

/// What Windows fills our windows with where nothing was drawn. Left to itself that is white, which glares until the first picture is there.
#[cfg(windows)]
fn blank(window: &Window, color: Option<[u8; 3]>) {
    use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, SetClassLongPtrW};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // SAFETY: the window is there and belongs to this thread, and only we gave its class a brush, so the old one is ours to delete.
    unsafe {
        let brush = color.map_or(std::ptr::null_mut(), |[r, g, b]| {
            CreateSolidBrush(u32::from_le_bytes([r, g, b, 0]))
        });
        let old = SetClassLongPtrW(handle.hwnd.get() as _, GCLP_HBRBACKGROUND, brush as isize);
        if old != 0 {
            DeleteObject(old as _);
        }
    }
}

/// Elsewhere whoever shows the windows decides it.
#[cfg(not(windows))]
fn blank(_: &Window, _: Option<[u8; 3]>) {}

/// Opens the card the person chose. One that can't draw must not keep them from the page where it is chosen.
fn on_the_chosen(place: Place, checker: Checker, desk: &Desk, tells: bool) -> Result<Screen> {
    let wanted = desk.preferences().text("graphics_card");
    let (screen, why) = match Screen::open(place.clone(), checker.clone(), &wanted) {
        Err(why) if !wanted.is_empty() => (Screen::open(place, checker, "")?, Some(why)),
        did => (did?, None),
    };
    let card = screen.card();
    let what = match why {
        Some(why) => format!("{wanted} can't draw, so Orrastra draws on {}: {why}", card.name()),
        None if !wanted.is_empty() && !card.all().iter().any(|c| **c == *wanted) => {
            format!("{wanted} is not here, so Orrastra draws on {}", card.name())
        }
        None => return Ok(screen),
    };
    if tells {
        desk.tell(&what, true);
    }
    Ok(screen)
}

impl Open {
    pub fn new(events: &ActiveEventLoop, all: &mut Shared, number: u32, spot: Spot, trial: bool) -> Result<Open> {
        let window = Arc::new(events.create_window(attributes(events, number, spot, trial))?);
        #[cfg(windows)]
        crate::devices::open(&window);
        #[cfg(windows)]
        if number == 0 {
            crate::shutdown::watch(&window, all.inside.desk());
        }
        let access = accesskit_winit::Adapter::with_event_loop_proxy(events, &window, all.to.clone());
        if number == 0 {
            all.clipboard = Some(Clipboard::open(&window, all.to.clone()));
        }
        let place = Place::new(window.clone(), false)?;
        let (to, checker) = (all.to.clone(), all.checker.clone());
        let letters = all.inside.ui_of(number).text.letters();
        let mut losses = (number == 0).then(lost::losses).into_iter().flatten();
        let programs = Folders::usual().map(|f| f.local.join("programs"));
        let (meter, desk) = (all.clocks.meter().clone(), all.inside.desk().clone());
        let prepare = move |card: &Arc<Card>| {
            if number == 0 {
                let log = desk.performance();
                log.draws_on(card.name(), card.driver(), card.number());
            }
            if let Some(folder) = &programs {
                card.keep_programs(folder);
            }
            let mut pen = Pen::new(card, letters.clone(), &desk)?;
            let meter = meter.clone();
            let mut lose = losses.next().map(|when| lost::Loss::new(card, when));
            Ok(move |work: &mut Work, canvas: &Image, picture: &Picture| {
                if lose.as_mut().is_some_and(lost::Loss::drawing) {
                    lose = None;
                }
                meter.card_took(work.times());
                pen.draw(work, canvas, picture)
            })
        };
        let desk = all.inside.desk().clone();
        std::thread::Builder::new().name("opens a card".into()).spawn(move || {
            let news = to.clone();
            let painter = on_the_chosen(place, checker, &desk, number == 0).and_then(|screen| {
                let card = screen.card();
                let cards = Cards {
                    name: card.name().into(),
                    driver: card.driver().into(),
                    all: card.all().to_vec(),
                };
                let painter = Painter::start(screen, prepare, move |n| {
                    let _ = news.send_event(What::Painter(number, n)); // fails only when all windows are gone
                })?;
                Ok((painter, cards))
            });
            let _ = to.send_event(What::Opened(number, painter));
        })?;
        let mut open = Open {
            number,
            window,
            painter: None,
            access,
            hands: Hands::default(),
            eyedropper: None,
            stale: true,
            acts: false,
            again: None,
            looks: None,
            moves: false,
            waits: false,
            typing: false,
            title: String::new(),
            cursor: Cursor::Arrow,
            theme: None,
            blank: true,
            scale: 1.0,
        };
        open.colors(all.inside.theme());
        blank(&open.window, Some(all.inside.theme().ground()));
        open.scale = open.scale_now(all);
        open.moved(all);
        Ok(open)
    }

    /// Its card is there: from now on it is seen.
    pub fn opened(&mut self, painter: Painter<Picture>) {
        self.painter = Some(painter);
        self.screen();
        self.window.set_visible(true);
        self.stale = true;
    }

    /// Its first picture is on the screen.
    pub fn shown(&mut self) {
        if std::mem::take(&mut self.blank) {
            blank(&self.window, None); // or it would flash while its size changes
        }
    }

    /// The title bar goes with the theme.
    fn colors(&mut self, theme: Theme) {
        if self.theme.replace(theme) != Some(theme) {
            self.window.set_theme(Some(match theme {
                Theme::Light => winit::window::Theme::Light,
                Theme::Dark | Theme::Contrast => winit::window::Theme::Dark,
            }));
        }
    }

    /// Whether [`Open::picture`] would make one now.
    pub fn wants(&self) -> bool {
        let size = self.window.inner_size();
        self.stale && size.width > 0 && size.height > 0 && self.painter.as_ref().is_some_and(Painter::ready)
    }

    /// Makes the next picture. True when the other windows may have something new to show too.
    pub fn picture(&mut self, all: &mut Shared) -> bool {
        let main = self.number == 0;
        if main {
            if std::mem::take(&mut all.inside.look().trial) {
                all.player = Some(Player::new(With::Hall));
            }
            if let Some(player) = all.player.as_mut().filter(|_| all.clocks.started()) {
                if let Some(ended) = player.play(&mut all.inside, &mut self.hands, &mut all.clocks) {
                    all.player = None;
                    all.trial_failed = ended.is_err();
                    let report = ended.unwrap_or_else(|why| format!("{why:#}"));
                    println!("{report}");
                    all.inside.report(report);
                }
            } else if all.measured.elapsed() > Duration::from_secs(1) {
                all.measured = Instant::now();
                all.inside.measured(all.clocks.take());
            }
        }
        self.stale = false;
        let arranged = all.inside.arranged();
        let (picture, tree) = self.take_in(all);
        let tells = std::mem::take(&mut self.acts)
            || all.inside.arranged() != arranged
            || all.inside.carries() == Some(self.number);
        if let Some(what) = all.inside.doing() {
            all.clocks.meter().doing(what);
        }
        all.clocks.meter().window_took(all.inside.took());
        if all.inside.ui_of(self.number).access_on {
            all.clocks.meter().doing("a screen reader listens");
        }
        if main {
            all.clocks.sent(all.inside.answers());
            if all.player.is_some() {
                self.stale = true; // the hand never rests
                all.clocks.happened(true);
            }
        }
        if let Some(painter) = &self.painter {
            painter.show(picture, self.window.inner_size().into());
        }
        if let Some(tree) = tree {
            self.access.update_if_active(|| tree);
        }
        self.does_what_it_asks(all);
        tells
    }

    fn does_what_it_asks(&mut self, all: &mut Shared) {
        let asks = std::mem::take(&mut all.inside.ui_of(self.number).asks);
        self.again = asks.again.map(|s| Instant::now() + Duration::from_secs_f64(s));
        if self.typing != asks.typing.is_some() {
            self.typing = asks.typing.is_some();
            self.window.set_ime_allowed(self.typing);
        }
        if let Some(r) = asks.typing {
            let r = [r.x, r.y, r.w, r.h].map(|x| x * all.inside.size());
            let (at, size) = (LogicalPosition::new(r[0], r[1]), LogicalSize::new(r[2], r[3]));
            self.window.set_ime_cursor_area(at, size);
        }
        if asks.eyedropper != self.eyedropper.is_some() {
            self.eyedropper = asks.eyedropper.then(Eyedropper::new).flatten();
        }
        self.hands.endless(asks.endless);
        self.hands.go_round(&self.window, self.scale);
        if self.cursor != asks.cursor {
            self.cursor = asks.cursor;
            self.window.set_cursor(match asks.cursor {
                Cursor::Arrow => CursorIcon::Default,
                Cursor::Hand => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Wide => CursorIcon::EwResize,
                Cursor::Tall => CursorIcon::NsResize,
                Cursor::Grab => CursorIcon::Grabbing,
                Cursor::Cross => CursorIcon::Crosshair,
            });
        }
        self.colors(all.inside.theme());
        let title = all.inside.title(self.number);
        if self.title != title {
            self.window.set_title(&title);
            self.title = title;
        }
        if let Some(file) = all.inside.wants_file()
            && !std::mem::replace(&mut all.asks_file, true)
        {
            let material = all.inside.material_file_name();
            outside::ask_file(file, material, &all.inside.desk().now(), &self.window, all.to.clone());
        }
        if let Some(on) = all.inside.wants_opening() {
            let desk = all.inside.desk().clone();
            std::thread::spawn(move || match registry::open_scenes_here(on) {
                Ok(text) => desk.tell(&text, false),
                Err(e) => desk.tell(&format!("Windows could not be told: {e:#}"), true),
            });
        }
    }

    /// Answers everything the person did here since the last picture, and gives the one that shows it.
    pub fn take_in(&mut self, all: &mut Shared) -> (Picture, Option<TreeUpdate>) {
        let size = self.window.inner_size();
        let time = all.began.elapsed().as_secs_f64();
        let scale = self.scale_now(all);
        if scale != self.scale {
            // the mouse is where it was on the screen, and that is another point now
            self.hands.rescale(std::mem::replace(&mut self.scale, scale) / scale);
            self.moved(all);
        }
        let mut again = false;
        loop {
            let mut input = self.hands.input([size.width, size.height], scale, time);
            input.under = self.eyedropper.as_ref().and_then(Eyedropper::look);
            all.inside.ui_of(self.number).sees_screen = screen::SEEN;
            let (picture, tree) = all.inside.picture_in(self.number, input);
            let asks = &mut all.inside.ui_of(self.number).asks;
            let (copies, pastes) = (asks.copy.take(), std::mem::take(&mut asks.paste));
            let (copied, wants) = (all.inside.desk().take_copied(), all.inside.wants_objects());
            if let Some(clipboard) = &all.clipboard {
                copies.into_iter().for_each(|text| clipboard.copy(text));
                copied.into_iter().for_each(|piece| clipboard.copy_objects(piece));
                if pastes {
                    all.pastes = self.number;
                    clipboard.paste();
                }
                if wants {
                    clipboard.paste_objects();
                }
            }
            // once more when a tool moved a shape only while the picture was made: it would be seen a refresh of the screen later
            again = !again && all.inside.hand_is_ahead();
            if !self.hands.more() && !again {
                return (picture, tree);
            }
        }
    }

    fn scale_now(&self, all: &Shared) -> f32 {
        self.window.scale_factor() as f32 * all.inside.size()
    }

    /// Whether the mouse has gone after all, and Windows said nothing of it.
    pub fn has_left(&mut self, now: Instant) -> bool {
        if self.looks.is_none_or(|at| at > now) {
            return false;
        }
        let is_over = crate::devices::is_over(&self.window);
        self.looks = is_over.then_some(now + LOOKS);
        !is_over && self.hands.leave()
    }

    /// Hands on what happened to the window. True when it has something new to show.
    pub fn event(&mut self, event: winit::event::WindowEvent) -> bool {
        match event {
            winit::event::WindowEvent::CursorLeft { .. } if crate::devices::is_over(&self.window) => {
                self.looks = Some(Instant::now() + LOOKS);
                return false;
            }
            // from here on Windows tells of the mouse again
            winit::event::WindowEvent::CursorMoved { .. } | winit::event::WindowEvent::CursorLeft { .. } => {
                self.looks = None;
            }
            _ => {}
        }
        let took = self.hands.take(event, self.scale);
        if took {
            self.hands.go_round(&self.window, self.scale);
        }
        took
    }

    pub fn access(&mut self, event: &winit::event::WindowEvent) {
        self.access.process_event(&self.window, event);
    }

    pub fn add(&mut self, event: Event) {
        self.hands.add(event);
        self.stale = true;
        self.acts = true;
    }

    /// It has no card for now, and says so where it can.
    pub fn loses(&mut self) {
        self.waits = true;
        self.title = "Waiting for the graphics card - Orrastra".into(); // until the next picture
        self.window.set_title(&self.title);
    }

    /// The window may be on another screen now, with another pace.
    pub fn screen(&self) {
        let pace = self.window.current_monitor().and_then(|m| m.refresh_rate_millihertz());
        if let (Some(pace), Some(painter)) = (pace, &self.painter) {
            painter.refreshes(pace as f32 / 1000.0);
        }
    }

    /// Tells where the window is now.
    pub fn moved(&self, all: &mut Shared) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.window.is_minimized() == Some(true) {
            return; // it comes back to where it was
        }
        let system = self.window.scale_factor() as f32;
        let [w, h] = [size.width as f32, size.height as f32];
        let spot = Spot {
            at: self.window.outer_position().ok().map(|p| [p.x, p.y]),
            size: [w / system, h / system],
            maximized: self.window.is_maximized(),
        };
        let inner = self.window.inner_position().ok().map(|p| Inner {
            area: rect(p.x as f32, p.y as f32, w, h),
            scale: self.scale_now(all),
        });
        all.inside.placed(self.number, spot, inner);
    }

    /// Goes to this screen, if it isn't on it.
    pub fn comes_to(&self, monitor: &MonitorHandle, spot: Spot) {
        self.window.set_minimized(false);
        if self.window.current_monitor().as_ref() == Some(monitor) {
            return;
        }
        self.window.set_maximized(false);
        let spot = spot.on(&[screen(monitor)]);
        if let Some([x, y]) = spot.at {
            self.window.set_outer_position(PhysicalPosition::new(x, y));
        }
        let size = LogicalSize::new(spot.size[0], spot.size[1]);
        let _ = self.window.request_inner_size(size); // what came of it is told as an event
    }

    /// Lets go of the window. Gives its painter, which takes a moment to stop when it is dropped.
    pub fn close(self) -> Option<Painter<Picture>> {
        self.window.set_visible(false); // the painter may need a moment to stop
        drop(self.access); // on this thread, while there is a window
        self.painter
    }
}
