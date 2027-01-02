// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra. Opens the window with winit, hands on what happens in it, and shows the pictures that come back
//! (`orrastra_window` is its inside).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod broke;
mod clipboard;
mod devices;
mod hands;
mod leave;
mod lost;
mod open;
mod outside;
mod play;
mod registry;
mod screen;
#[cfg(windows)]
mod shutdown;
mod trouble;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{Result, anyhow};
use orrastra_core::{Clocks, Desk, Folders, RENDER, SIMULATE, Start, simulate_here};
use orrastra_gpu::{Checker, News, Painter};
use orrastra_ui::Event;
use orrastra_window::{Cards, File, Picture};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use devices::Puck;
use open::{Open, Shared};
use play::{Player, With};

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some(SIMULATE) => return simulate_here(),
        Some(RENDER) => return orrastra_output::render_here(),
        Some(orrastra_render::MAKE) => return orrastra_render::make_here(),
        _ => orrastra_render::can_make_elsewhere(),
    }
    std::panic::set_hook(Box::new(|what| {
        let trace = std::backtrace::Backtrace::force_capture();
        broke::note(&format!("{what}\n\n{trace}"));
        trouble::tell(&format!("Something in Orrastra broke.\n\n{what}"))
    }));
    orrastra_gpu::go_first();
    if let Err(e) = run() {
        trouble::tell(&format!("{e:#}"));
        leave::now(1);
    }
    leave::now(0)
}

fn run() -> Result<()> {
    // `--trial` plays the speed trial, prints how it went and closes. A file after it is played with instead of the hall.
    // `--trial --cuts` plays how well cuts follow the hand on the practice panel instead.
    // `--factory` starts as if the person had no preferences and never moved a panel, and leaves theirs alone. So does the trial.
    // `--safe` leaves out add-ons and scripts that run by themselves, `--offline` keeps add-ons from going online.
    let (options, files): (Vec<_>, Vec<_>) = std::env::args_os()
        .skip(1)
        .partition(|a| a.to_string_lossy().starts_with("--"));
    let has = |option| options.iter().any(|o| o == option);
    let trial = has("--trial");
    let factory = trial || has("--factory");
    let start = Start {
        safe: has("--safe"),
        offline: has("--offline"),
        ..Start::default()
    };
    let mut events = EventLoop::with_user_event();
    #[cfg(windows)]
    let devices = devices::listen(&mut events);
    let events = events.build()?;
    let to = events.create_proxy();
    #[cfg(windows)]
    let _ = devices.set(to.clone()); // the only time
    let awake = Arc::new(AtomicBool::new(false));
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
        Desk::open_in(folders, start, move || {
            if !awake.swap(true, Ordering::AcqRel) {
                let _ = to.send_event(What::Wake); // fails only when the window is gone, as below
            }
        })
    };
    if factory {
        desk.use_factory();
    }
    let file = files.first().map(|f| f.to_string_lossy().into_owned());
    if !trial {
        desk.begin(files.first().map(Into::into));
    }
    let layout = Folders::usual().map(|f| f.local.join("layout.json"));
    let mut app = App {
        to,
        awake,
        desk: desk.clone(),
        layout: layout.filter(|_| !factory),
        all: None,
        open: BTreeMap::new(),
        stopping: vec![],
        failed: None,
        left: false,
        trial: trial.then(|| match file {
            _ if has("--cuts") => With::Cuts,
            Some(file) => With::Scene(file),
            None => With::Hall,
        }),
        trial_failed: false,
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
    if app.trial_failed {
        leave::now(1); // it said why; a box would keep whoever started it waiting
    }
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
pub enum What {
    /// The scene, a job or a script has something new.
    Wake,
    /// The card of this window is open, or can't be.
    Opened(u32, Result<(Painter<Picture>, Cards)>),
    Painter(u32, News),
    Beat,
    Access(accesskit_winit::Event),
    Pasted(String),
    /// A piece of a scene from the clipboard, or whatever is there.
    PastedObjects(String),
    /// From a 3D mouse.
    #[cfg_attr(not(windows), allow(dead_code))]
    Puck(Puck),
    /// A file dialog is closed, maybe without a file.
    Chosen(File, Option<std::path::PathBuf>),
}

impl From<accesskit_winit::Event> for What {
    fn from(e: accesskit_winit::Event) -> What {
        What::Access(e)
    }
}

struct App {
    to: EventLoopProxy<What>,
    awake: Arc<AtomicBool>,
    desk: Desk,
    layout: Option<std::path::PathBuf>,
    all: Option<Shared>,
    /// By their numbers, the main window first.
    open: BTreeMap<u32, Open>,
    /// Painters of closed windows that are stopping, while other windows go on.
    stopping: Vec<JoinHandle<()>>,
    failed: Option<anyhow::Error>,
    /// The person closed it when it could not ask whether to save.
    left: bool,
    /// It was started only to play the speed trial.
    trial: Option<With>,
    trial_failed: bool,
}

impl App {
    fn start(&mut self, events: &ActiveEventLoop) {
        let mut inside = orrastra_window::Window::open(self.desk.clone(), self.layout.take());
        inside.system(outside::system(events));
        if let Some(how) = broke::last_time().filter(|_| self.trial.is_none()) {
            if let Some(process) = broke::process(&how) {
                self.desk.performance().broke_in(process);
            }
            inside.broke(how);
        }
        if self.trial.is_none() {
            inside.offer_sessions();
        }
        let to = self.to.clone();
        let now = Instant::now();
        let clocks = Clocks::start(move || {
            let _ = to.send_event(What::Beat);
        });
        self.desk.log_performance(Some(clocks.meter().clone()));
        self.all = Some(Shared {
            to: self.to.clone(),
            inside,
            checker: Checker::default(),
            clipboard: None,
            pastes: 0,
            clocks,
            measured: now,
            began: now,
            asks_file: false,
            cards: Cards::default(),
            player: self.trial.clone().map(Player::new),
            trial_failed: false,
        });
        self.windows(events);
    }

    /// Opens and closes windows until those are there that the layout has.
    fn windows(&mut self, events: &ActiveEventLoop) {
        let Some(all) = &mut self.all else { return };
        let wanted = all.inside.windows();
        for gone in self
            .open
            .extract_if(.., |number, _| !wanted.iter().any(|w| w.0 == *number))
        {
            let painter = gone.1.close();
            self.stopping.retain(|one| !one.is_finished());
            self.stopping.push(std::thread::spawn(move || drop(painter)));
        }
        for (number, spot) in wanted {
            if self.open.contains_key(&number) {
                continue;
            }
            match Open::new(events, all, number, spot, self.trial.is_some()) {
                Ok(open) => drop(self.open.insert(number, open)),
                Err(e) => return self.broke(events, number, e),
            }
        }
        if let Some(monitor) = all
            .inside
            .gathers()
            .and_then(|front| self.open.get(&front)?.window.current_monitor())
        {
            for (number, spot) in all.inside.windows() {
                if let Some(open) = self.open.get(&number) {
                    open.comes_to(&monitor, spot);
                }
            }
        }
    }

    /// Nothing can be drawn into this window. Without the main one Orrastra has to close.
    fn broke(&mut self, events: &ActiveEventLoop, number: u32, why: anyhow::Error) {
        match &mut self.all {
            Some(all) if number != 0 => {
                all.inside.gone(number);
                let text = format!("A window could not be shown, so its panels are back in this one: {why:#}");
                all.inside.desk().tell(&text, true);
                self.changed(false);
            }
            _ => self.stop(events, why),
        }
    }

    fn stop(&mut self, events: &ActiveEventLoop, why: anyhow::Error) {
        self.failed.get_or_insert(why); // the first one is the cause
        if let Some(all) = &mut self.all {
            all.inside.close(); // what is still being typed goes into the scene
            self.open.values_mut().for_each(|open| drop(open.take_in(all)));
        }
        self.close();
        events.exit();
    }

    /// Lets go of the windows while their events still run, as winit wants, and counts what Vulkan's checker saw.
    fn close(&mut self) {
        let Some(mut all) = self.all.take() else { return };
        // the main one last: it is the one a person looks at
        while let Some((_, open)) = self.open.pop_last() {
            drop(open.close());
        }
        // Each waits for two seconds at most. The program must not end while one of them is still inside the driver.
        for one in self.stopping.drain(..) {
            let _ = one.join();
        }
        all.inside.keep();
        let mistakes = all.checker.mistakes();
        if mistakes > 0 {
            self.failed
                .get_or_insert(anyhow!("Vulkan's checker found {mistakes} mistakes"));
        }
    }

    /// Something is new that any window may show.
    fn changed(&mut self, by_hand: bool) {
        self.open.values_mut().for_each(|open| open.stale = true);
        if let Some(all) = &mut self.all {
            all.clocks.happened(by_hand);
        }
    }

    fn pictures(&mut self) {
        let Some(all) = &mut self.all else { return };
        for number in self.open.keys().copied().collect::<Vec<_>>() {
            let Some(open) = self.open.get_mut(&number) else {
                continue;
            };
            if open.wants() && open.picture(all) {
                let others = self.open.values_mut().filter(|o| o.number != number);
                others.for_each(|o| o.stale = true);
            }
        }
    }
}

impl ApplicationHandler<What> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.all.is_none() {
            self.start(events);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, what: What) {
        let Some(all) = &mut self.all else { return };
        match what {
            What::Beat => all.clocks.beat(),
            What::Wake => {
                self.awake.store(false, Ordering::Release);
                self.changed(false);
            }
            What::Opened(number, painter) => match (self.open.get_mut(&number), painter) {
                (Some(open), Ok((painter, cards))) => {
                    open.opened(painter);
                    if number == 0 {
                        all.cards = cards;
                        all.inside.draws_on(all.cards.clone());
                    }
                }
                (Some(_), Err(e)) => self.broke(events, number, e),
                // the window was closed meanwhile
                (None, painter) => self.stopping.push(std::thread::spawn(move || drop(painter))),
            },
            What::Painter(_, News::Bright(_)) => {} // it doesn't ask for an HDR screen yet
            What::Painter(_, News::Ready) => {}     // about_to_wait makes the next one
            What::Painter(number, News::Shown(at)) => {
                if let Some(open) = self.open.get_mut(&number) {
                    open.shown();
                }
                if number != 0 {
                    return;
                }
                if self.trial.is_some()
                    && !all.clocks.started()
                    && let Some(open) = self.open.get(&0)
                {
                    let size = open.window.inner_size();
                    println!(
                        "{} x {} pixels at scale {}, first picture {:.0} ms after the window was asked for",
                        size.width,
                        size.height,
                        open.window.scale_factor(),
                        (at - all.began).as_secs_f64() * 1000.0
                    );
                }
                all.clocks.shown(at);
            }
            What::Painter(number, News::Lost) => {
                all.inside.desk().performance().fact("The graphics card was lost");
                if let Some(open) = self.open.get_mut(&number) {
                    open.loses();
                }
            }
            What::Painter(number, News::Back(other)) => {
                if let Some(open) = self.open.get_mut(&number) {
                    open.waits = false;
                }
                if let Some(name) = other.as_ref().filter(|_| number == 0) {
                    // its driver is not known here
                    (all.cards.name, all.cards.driver) = (name.to_string(), String::new());
                    all.inside.draws_on(all.cards.clone());
                }
                let text = match other {
                    None => "The graphics card was restarted. Nothing is lost".into(),
                    Some(card) => format!("Now drawing on {card}, as the graphics card is gone. Nothing is lost"),
                };
                all.inside.desk().tell(&text, false);
                self.changed(false);
            }
            What::Painter(number, News::Broke(e)) if self.open.contains_key(&number) => self.broke(events, number, e),
            What::Painter(_, News::Broke(_)) => {} // of a window that is gone
            What::Pasted(text) => {
                let number = all.pastes;
                if let Some(open) = self.open.get_mut(&number) {
                    open.add(Event::Paste(text));
                    all.clocks.happened(true);
                }
            }
            What::PastedObjects(piece) => {
                all.inside.paste(&piece);
                self.changed(false);
            }
            What::Puck(said) => {
                // the view it moves may be in another window than the keyboard
                let at = all.inside.looks_in();
                for open in self.open.values_mut() {
                    match said {
                        Puck::Key(_) if open.number != at => continue,
                        said => open.hands.puck(said),
                    }
                    open.stale |= open.number == at;
                    open.acts |= open.number == at && matches!(said, Puck::Key(_));
                }
                all.clocks.happened(true);
            }
            What::Chosen(file, path) => {
                all.asks_file = false;
                all.inside.chosen(file, path.as_deref());
                self.changed(false);
            }
            What::Access(e) => {
                let Some(open) = self.open.values_mut().find(|o| o.window.id() == e.window_id) else {
                    return;
                };
                let ui = all.inside.ui_of(open.number);
                match e.window_event {
                    accesskit_winit::WindowEvent::InitialTreeRequested => ui.access_on = true,
                    accesskit_winit::WindowEvent::ActionRequested(a) => open.add(Event::Access(a)),
                    accesskit_winit::WindowEvent::AccessibilityDeactivated => ui.access_on = false,
                }
                open.stale = true;
                all.clocks.happened(true);
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(all) = &mut self.all else { return };
        if let WindowEvent::Focused(false) = event {
            // nobody tells us any more how it is pushed
            self.open
                .values_mut()
                .for_each(|open| open.hands.puck(Puck::Push([0.0; 6])));
        }
        let Some(open) = self.open.values_mut().find(|o| o.window.id() == id) else {
            return;
        };
        open.access(&event);
        match &event {
            // Settings of the system can have changed while the person was elsewhere.
            WindowEvent::Focused(true) | WindowEvent::ThemeChanged(_) => {
                if matches!(event, WindowEvent::Focused(_)) {
                    all.inside.used(open.number);
                }
                all.inside.system(outside::system(events));
                open.stale = true;
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                open.moves = true;
                open.screen();
            }
            _ => {}
        }
        match event {
            WindowEvent::CloseRequested if open.number != 0 => {
                all.inside.gone(open.number);
                self.changed(true);
            }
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
                all.inside.close();
                self.changed(true);
            }
            WindowEvent::Resized(_) | WindowEvent::RedrawRequested | WindowEvent::ScaleFactorChanged { .. } => {
                open.stale = true;
                all.clocks.happened(false);
            }
            WindowEvent::DroppedFile(path) => {
                all.inside.dropped(&path);
                self.changed(true);
            }
            event => {
                // only looking around with the mouse changes nothing for the other windows
                let acts = !matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::CursorLeft { .. });
                if open.event(event) {
                    open.stale = true;
                    open.acts |= acts;
                    all.clocks.happened(true);
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        for open in self.open.values_mut() {
            if open.again.take_if(|a| *a <= now).is_some() {
                open.stale = true;
            }
            open.stale |= open.has_left(now);
            // Only now: Windows says first where a window goes, and that it is maximized a moment later. Between the two it would
            // pass for a window that somebody made as big as the screen.
            if std::mem::take(&mut open.moves)
                && let Some(all) = &mut self.all
            {
                open.moved(all);
            }
        }
        self.pictures();
        self.windows(events);
        let Some(all) = &self.all else { return };
        if all.inside.closed() || self.trial.is_some() && all.player.is_none() {
            self.trial_failed = self.trial.is_some() && all.trial_failed;
            self.close();
            events.exit();
            return;
        }
        let next = self.open.values().flat_map(|o| [o.again, o.looks]).flatten().min();
        events.set_control_flow(if self.open.values().any(Open::wants) {
            ControlFlow::Poll // one window's picture made another's old
        } else {
            next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }
}
