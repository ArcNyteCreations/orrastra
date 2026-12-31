// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra. Opens the window with winit, hands on what happens in it, and shows the pictures that come back
//! (`orrastra_window` is its inside).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod broke;
mod clipboard;
mod devices;
mod hands;
mod lost;
mod outside;
mod play;
mod registry;
#[cfg(windows)]
mod shutdown;
mod trouble;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use orrastra_core::{Clocks, Desk, Folders};
use orrastra_gpu::{Card, Checker, Image, News, Painter, Screen, Work};
use orrastra_ui::accesskit::TreeUpdate;
use orrastra_ui::{Cursor, Event};
use orrastra_window::{Cards, File, Pen, Picture};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{CursorIcon, Window, WindowId};

use hands::Hands;
use outside::Clipboard;
use play::Player;

fn main() {
    std::panic::set_hook(Box::new(|what| {
        let trace = std::backtrace::Backtrace::force_capture();
        broke::note(&format!("{what}\n\n{trace}"));
        trouble::tell(&format!("Something in Orrastra broke.\n\n{what}"))
    }));
    if let Err(e) = run() {
        trouble::tell(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut events = EventLoop::with_user_event();
    #[cfg(windows)]
    let devices = devices::listen(&mut events);
    let events = events.build()?;
    let to = events.create_proxy();
    #[cfg(windows)]
    let _ = devices.set(to.clone()); // the only time
    let awake = Arc::new(AtomicBool::new(false));
    // `--trial` plays the speed trial, prints how it went and closes. A file after it is played with instead of the hall.
    // `--factory` starts as if the person had no preferences, and leaves theirs alone. So does the trial.
    let mut words = std::env::args_os().skip(1).peekable();
    let factory = words.next_if(|w| w == "--factory").is_some();
    let word = words.next();
    let trial = word.as_ref().is_some_and(|w| w == "--trial");
    // what the trial does is nobody's work, so it is not kept among the person's
    let own = trial && std::env::var_os("ORRASTRA_HOME").is_none();
    let aside = own.then(|| std::env::temp_dir().join(format!("orrastra-trial-{}", std::process::id())));
    let folders = match &aside {
        Some(aside) => Some(Folders {
            person: aside.join("person"),
            local: aside.join("local"),
        }),
        None => Folders::usual(),
    };
    let desk = {
        let (to, awake) = (to.clone(), awake.clone());
        // Many wakes before the window comes round to them are one.
        Desk::open_in(folders, move || {
            if !awake.swap(true, Ordering::AcqRel) {
                let _ = to.send_event(What::Wake); // fails only when the window is gone, as below
            }
        })
    };
    if factory || trial {
        desk.use_factory();
    }
    if let Some(file) = word.filter(|_| !trial) {
        desk.run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    }
    let mut app = App {
        to,
        awake,
        desk: desk.clone(),
        open: None,
        failed: None,
        left: false,
        trial: trial.then(|| words.next().map(|f| f.to_string_lossy().into_owned())),
    };
    let ran = events.run_app(&mut app);
    // the window is gone; what is being saved gets on disk, and after a failure the next start offers the rest
    let kept = match app.failed {
        Some(_) => desk.break_off(),
        None => {
            desk.close();
            Ok(())
        }
    };
    if let Some(aside) = aside {
        let _ = std::fs::remove_dir_all(aside);
    }
    ran?;
    let Some(why) = app.failed else { return Ok(()) };
    if !desk.now().changed() {
        return if app.left { Ok(()) } else { Err(why) };
    }
    Err(match kept {
        Ok(()) => anyhow!(
            "{why:#}\n\nYour work is safe, with everything you did. Start Orrastra again, and it offers to go on where you were"
        ),
        Err(e) => why.context(format!("Your last changes could not be saved: {e:#}")),
    })
}

/// What reaches the window's thread from others.
#[derive(Debug)]
pub enum What {
    /// The scene, a job or a script has something new.
    Wake,
    Painter(News),
    Beat,
    Access(accesskit_winit::Event),
    Pasted(String),
    /// From a 3D mouse.
    #[cfg_attr(not(windows), allow(dead_code))]
    Puck(devices::Puck),
    /// A file dialog is closed, maybe without a file.
    Chosen(File, Option<std::path::PathBuf>),
}

impl From<accesskit_winit::Event> for What {
    fn from(e: accesskit_winit::Event) -> What {
        What::Access(e)
    }
}

/// A 4K screen.
const TARGET: PhysicalSize<u32> = PhysicalSize::new(3840, 2160);

struct App {
    to: EventLoopProxy<What>,
    awake: Arc<AtomicBool>,
    desk: Desk,
    open: Option<Open>,
    failed: Option<anyhow::Error>,
    /// The person closed it when it could not ask whether to save.
    left: bool,
    /// It was started only to play the speed trial.
    trial: Option<Option<String>>, // and its scene
}

struct Open {
    painter: Painter<Picture>,
    window: Arc<Window>,
    checker: Checker,
    inside: orrastra_window::Window,
    access: accesskit_winit::Adapter,
    hands: Hands,
    clipboard: Clipboard,
    clocks: Clocks,
    measured: Instant,
    began: Instant,
    /// Something happened that the last picture does not show.
    stale: bool,
    /// Make a picture then, though nothing happens.
    again: Option<Instant>,
    typing: bool,
    title: String,
    cursor: Cursor,
    asks_file: bool,
    /// There is no graphics card right now, so no picture and no question can be shown.
    waits: bool,
    cards: Cards,
    player: Option<Player>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let mut look = Window::default_attributes()
            .with_title("Orrastra")
            .with_visible(false) // a screen reader has to know it before it is seen
            .with_min_inner_size(LogicalSize::new(640, 400))
            .with_inner_size(LogicalSize::new(1440, 860));
        // tests/killed.rs asks for the versions, and not for how fast it is
        if self.trial.is_some() && std::env::var_os("ORRASTRA_TELL_VERSIONS").is_none() {
            // the screen we aim at, also on a PC with a smaller one: Windows lets a window be that large when its most is
            look = look.with_inner_size(TARGET).with_max_inner_size(TARGET);
        }
        let window = Arc::new(events.create_window(look)?);
        #[cfg(windows)]
        devices::open(&window);
        let access = accesskit_winit::Adapter::with_event_loop_proxy(events, &window, self.to.clone());
        let wanted = self.desk.preferences().text("graphics_card");
        let draws = |name: &str| -> Result<_> {
            let card = Arc::new(Card::open_named(Some(window.display_handle()?.as_raw()), name)?);
            let screen = Screen::new(&card, window.clone(), false)?;
            Ok((card, screen))
        };
        // a chosen card that can't draw must not keep the person from the page where it is chosen
        let (card, screen) = match draws(&wanted) {
            Err(why) if !wanted.is_empty() => {
                let other = draws("")?;
                let text = format!("{wanted} can't draw, so Orrastra draws on {}: {why}", other.0.name());
                self.desk.tell(&text, true);
                other
            }
            did => did?,
        };
        if !wanted.is_empty() && !card.all().iter().any(|c| **c == *wanted) {
            let text = format!("{wanted} is not here, so Orrastra draws on {}", card.name());
            self.desk.tell(&text, true);
        }
        let mut inside = orrastra_window::Window::new(self.desk.clone());
        let cards = Cards {
            name: card.name().into(),
            driver: card.driver().into(),
            all: card.all().to_vec(),
        };
        inside.draws_on(cards.clone());
        if let Some(how) = broke::last_time().filter(|_| self.trial.is_none()) {
            inside.broke(how);
        }
        if self.trial.is_none() {
            inside.offer();
        }
        #[cfg(windows)]
        shutdown::watch(&window, &self.desk);
        let (to, letters) = (self.to.clone(), inside.ui.text.letters());
        let checker = card.checker();
        drop(card); // the painter has it, and opens another when it is lost
        let mut losses = lost::losses();
        let programs = Folders::usual().map(|f| f.local.join("programs"));
        let painter = Painter::start(
            screen,
            move |card| {
                if let Some(after) = losses.next() {
                    lost::lose(card, after);
                }
                if let Some(folder) = &programs {
                    card.keep_programs(folder);
                }
                let mut pen = Pen::new(card, letters.clone())?;
                Ok(move |work: &mut Work, canvas: &Image, picture: &Picture| pen.draw(work, canvas, picture))
            },
            move |news| {
                let _ = to.send_event(What::Painter(news));
            },
        )?;
        let to = self.to.clone();
        let clocks = Clocks::start(move || {
            let _ = to.send_event(What::Beat);
        });
        window.set_visible(true);
        let now = Instant::now();
        let open = Open {
            painter,
            checker,
            inside,
            access,
            hands: Hands::default(),
            clipboard: Clipboard::open(self.to.clone()),
            clocks,
            measured: now,
            began: now,
            stale: true,
            again: None,
            typing: false,
            title: String::new(),
            cursor: Cursor::Arrow,
            asks_file: false,
            waits: false,
            cards,
            player: self.trial.clone().map(Player::new),
            window,
        };
        open.screen();
        self.open = Some(open);
        Ok(())
    }

    fn stop(&mut self, events: &ActiveEventLoop, why: anyhow::Error) {
        self.failed.get_or_insert(why); // the first one is the cause
        if let Some(open) = &mut self.open {
            open.inside.close(); // what is still being typed goes into the scene
            open.take_in();
        }
        self.close();
        events.exit();
    }

    /// Lets go of the window while its events still run, as winit wants, and counts what Vulkan's checker saw.
    fn close(&mut self) {
        let Some(open) = self.open.take() else { return };
        open.window.set_visible(false); // the painter may need a moment to stop
        let checker = open.checker.clone();
        drop(open);
        if checker.mistakes() > 0 {
            self.failed
                .get_or_insert(anyhow!("Vulkan's checker found {} mistakes", checker.mistakes()));
        }
    }
}

impl Open {
    /// Makes the next picture, if there is something new and room for it.
    fn picture(&mut self, to: &EventLoopProxy<What>) {
        let size = self.window.inner_size();
        if !self.stale || size.width == 0 || size.height == 0 || !self.painter.ready() {
            return;
        }
        if std::mem::take(&mut self.inside.look().trial) {
            self.player = Some(Player::new(None));
        }
        if let Some(player) = self.player.as_mut().filter(|_| self.clocks.started()) {
            if let Some(report) = player.play(&mut self.inside, &mut self.hands, &mut self.clocks) {
                self.player = None;
                println!("{report}");
                self.inside.report(report);
            }
        } else if self.measured.elapsed() > Duration::from_secs(1) {
            self.measured = Instant::now();
            self.inside.measured(self.clocks.take());
        }
        self.stale = false;
        let (picture, tree) = self.take_in();
        self.clocks.sent();
        if self.player.is_some() {
            self.changed(true); // the hand never rests
        }
        self.painter.show(picture, size.into());
        if let Some(tree) = tree {
            self.access.update_if_active(|| tree);
        }

        let asks = std::mem::take(&mut self.inside.ui.asks);
        self.again = asks.again.map(|s| Instant::now() + Duration::from_secs_f64(s));
        if self.typing != asks.typing.is_some() {
            self.typing = asks.typing.is_some();
            self.window.set_ime_allowed(self.typing);
        }
        if let Some(r) = asks.typing {
            let (at, size) = (LogicalPosition::new(r.x, r.y), LogicalSize::new(r.w, r.h));
            self.window.set_ime_cursor_area(at, size);
        }
        self.hands.endless(asks.endless);
        self.hands.go_round(&self.window);
        if self.cursor != asks.cursor {
            self.cursor = asks.cursor;
            self.window.set_cursor(match asks.cursor {
                Cursor::Arrow => CursorIcon::Default,
                Cursor::Hand => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Wide => CursorIcon::EwResize,
                Cursor::Tall => CursorIcon::NsResize,
                Cursor::Grab => CursorIcon::Grabbing,
            });
        }
        let title = self.inside.title();
        if self.title != title {
            self.window.set_title(&title);
            self.title = title;
        }
        if let Some(file) = self.inside.wants_file()
            && !std::mem::replace(&mut self.asks_file, true)
        {
            outside::ask_file(file, &self.inside.desk().now().name(), &self.window, to.clone());
        }
        if let Some(on) = self.inside.wants_opening() {
            let desk = self.inside.desk().clone();
            std::thread::spawn(move || match registry::open_scenes_here(on) {
                Ok(text) => desk.tell(&text, false),
                Err(e) => desk.tell(&format!("Windows could not be told: {e:#}"), true),
            });
        }
    }

    /// Answers everything the person did since the last picture, and gives the one that shows it.
    fn take_in(&mut self) -> (Picture, Option<TreeUpdate>) {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor() as f32;
        let time = self.began.elapsed().as_secs_f64();
        loop {
            let input = self.hands.input([size.width, size.height], scale, time);
            let (picture, tree) = self.inside.picture(input);
            let asks = &mut self.inside.ui.asks;
            if let Some(text) = asks.copy.take() {
                self.clipboard.copy(text);
            }
            if std::mem::take(&mut asks.paste) {
                self.clipboard.paste();
            }
            if !self.hands.more() {
                return (picture, tree);
            }
        }
    }

    /// The window may be on another screen now, with another pace.
    fn screen(&self) {
        let pace = self.window.current_monitor().and_then(|m| m.refresh_rate_millihertz());
        if let Some(pace) = pace {
            self.painter.refreshes(pace as f32 / 1000.0);
        }
    }

    fn changed(&mut self, by_hand: bool) {
        self.stale = true;
        self.clocks.happened(by_hand);
    }
}

impl ApplicationHandler<What> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none()
            && let Err(e) = self.open(events)
        {
            self.stop(events, e);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, what: What) {
        let Some(open) = &mut self.open else { return };
        match what {
            What::Beat => open.clocks.beat(),
            What::Wake => {
                self.awake.store(false, Ordering::Release);
                open.changed(false);
            }
            What::Painter(News::Ready) => {} // about_to_wait makes the next one
            What::Painter(News::Shown(at)) => {
                if self.trial.is_some() && !open.clocks.started() {
                    let size = open.window.inner_size();
                    println!(
                        "{} x {} pixels at scale {}, first picture {:.0} ms after the window opened",
                        size.width,
                        size.height,
                        open.window.scale_factor(),
                        (at - open.began).as_secs_f64() * 1000.0
                    );
                }
                open.clocks.shown(at);
            }
            What::Painter(News::Lost) => {
                open.waits = true;
                open.title = "Waiting for the graphics card - Orrastra".into(); // until the next picture
                open.window.set_title(&open.title);
            }
            What::Painter(News::Back(other)) => {
                open.waits = false;
                if let Some(name) = &other {
                    // its driver is not known here
                    (open.cards.name, open.cards.driver) = (name.to_string(), String::new());
                    open.inside.draws_on(open.cards.clone());
                }
                let text = match other {
                    None => "The graphics card was restarted. Nothing is lost".into(),
                    Some(card) => format!("Now drawing on {card}, as the graphics card is gone. Nothing is lost"),
                };
                open.inside.desk().tell(&text, false);
                open.changed(false);
            }
            What::Painter(News::Broke(e)) => self.stop(events, e),
            What::Pasted(text) => {
                open.hands.add(Event::Paste(text));
                open.changed(true);
            }
            What::Puck(said) => {
                open.hands.puck(said);
                open.changed(true);
            }
            What::Chosen(file, path) => {
                open.asks_file = false;
                open.inside.chosen(file, path.as_deref());
                open.changed(false);
            }
            What::Access(e) => {
                match e.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => open.inside.ui.access_on = true,
                    accesskit_winit::WindowEvent::ActionRequested(a) => open.hands.add(Event::Access(a)),
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => open.inside.ui.access_on = false,
                }
                open.changed(true);
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        open.access.process_event(&open.window, &event);
        match event {
            WindowEvent::CloseRequested if open.waits => {
                self.left = true;
                self.stop(
                    events,
                    anyhow!("Orrastra was closed while it waited for the graphics card."),
                );
            }
            WindowEvent::CloseRequested => {
                if open.window.is_minimized() == Some(true) {
                    open.window.set_minimized(false); // to see the question, if there is one
                }
                open.inside.close();
                open.changed(true);
            }
            WindowEvent::Resized(_) | WindowEvent::RedrawRequested | WindowEvent::ScaleFactorChanged { .. } => {
                open.changed(false);
            }
            WindowEvent::Moved(_) => open.screen(),
            WindowEvent::DroppedFile(path) => {
                open.inside.dropped(&path);
                open.changed(true);
            }
            event => {
                let scale = open.window.scale_factor() as f32;
                if open.hands.take(event, scale) {
                    open.hands.go_round(&open.window);
                    open.changed(true);
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        if open.again.is_some_and(|a| a <= Instant::now()) {
            open.again = None;
            open.changed(false);
        }
        open.picture(&self.to);
        events.set_control_flow(open.again.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        if open.inside.closed() || self.trial.is_some() && open.player.is_none() {
            self.close();
            events.exit();
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }
}
