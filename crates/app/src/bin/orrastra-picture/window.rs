// SPDX-License-Identifier: GPL-3.0-or-later
//! The picture in a window while it gets cleaner, and whether that window keeps its pace: it draws anew with every refresh of the screen, as
//! one does in which something plays, while the engine keeps the same card busy.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use orrastra_color::{Check, Colors, Grade, Output, views};
use orrastra_core::{Desk, Folders, Rendered, Start};
use orrastra_gpu::{Card, Image, News, Painter, Screen, Work};
use orrastra_render::trials::look;
use orrastra_render::{Done, Follows, Heard, Lay, Load, OnCard, Order, Pixel, Renderer, Shown, Subject};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::Key;
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{Window, WindowId};

use crate::{Asked, subject_from, watch};

enum Told {
    Window(News),
    Engine(Heard),
}

/// What a stretch of time came to.
#[derive(Default)]
struct Tally {
    /// Milliseconds from one picture of the window to the next.
    gaps: Vec<f32>,
    /// And from asking for one until the card was done with it.
    lags: Vec<f32>,
    last: Option<Instant>,
    done: Done,
    load: Load,
    seconds: f32,
    /// Pictures of the engine, and how long after the order the first came.
    pictures: u32,
    first: Option<f32>,
}

impl Tally {
    fn text(&mut self, name: &str) -> String {
        self.gaps.sort_by(f32::total_cmp);
        self.lags.sort_by(f32::total_cmp);
        let of = |all: &[f32], part: f32| {
            let last = all.len().saturating_sub(1);
            all.get((last as f32 * part) as usize).copied().unwrap_or(0.0)
        };
        let at = |part: f32| of(&self.gaps, part);
        let over = self.gaps.iter().filter(|g| **g > 33.4).count();
        let s = self.seconds.max(1e-6);
        format!(
            "{name}\n    window: {} pictures, half under {:.1} ms, 99 of 100 under {:.1}, longest {:.1}, {over} over 33.4\n    \
             from asked to done: 99 of 100 under {:.1} ms, longest {:.1}\n    \
             engine: {:.1} million paths/s, card busy {:.0} %, longest work {:.1} ms, beside the paths {:.1}, {} pictures, the first after {}\n",
            self.gaps.len(),
            at(0.5),
            at(0.99),
            at(1.0),
            of(&self.lags, 0.99),
            of(&self.lags, 1.0),
            self.done.samples as f32 / s / 1e6,
            self.load.busy / 10.0 / s,
            self.load.longest,
            self.load.longest_other,
            self.pictures,
            self.first.map_or("?".into(), |f| format!("{:.1} ms", f * 1e3)),
        )
    }
}

/// What the measuring run does, one after the other.
#[derive(Clone, Copy, PartialEq)]
enum Now {
    /// One picture, all the time.
    Renders,
    /// Nothing, so that the card falls asleep.
    Rests(u32),
    /// The first move after that.
    Moves(u32),
    /// The eye turns with every picture of the window.
    Turns,
    Over,
}

struct Open {
    // in the order they have to go
    painter: Painter<()>,
    renderer: Arc<Renderer>,
    window: Arc<Window>,
}

struct App {
    asked: Asked,
    desk: Desk,
    subject: Arc<Subject>,
    grade: Grade,
    output: Output,
    /// Both and what was asked for, worked out.
    colors: Arc<Colors>,
    /// Whether the window may use an HDR screen.
    bright: Arc<AtomicBool>,
    news: EventLoopProxy<Told>,
    open: Option<Open>,
    failed: Option<anyhow::Error>,
    /// How far the eye went round what it looks at, up, and nearer.
    eye: [f64; 3],
    hand: Option<[f64; 2]>,
    drags: bool,
    /// The title says what a click read.
    read: bool,
    ordered: (u64, Instant),
    now: (Now, Instant),
    tally: Tally,
    report: String,
    /// When it was last written.
    written: Instant,
    /// When the pictures on their way were asked for.
    asked_at: VecDeque<Instant>,
}

/// What is at a pixel, in words.
pub fn said(at: [u32; 2], pixel: &Pixel, colors: &Colors, subject: &Subject) -> String {
    let [r, g, b] = pixel.light;
    let seen = colors.bytes(pixel.light, at);
    let there = match subject.things.iter().find(|t| t.id == pixel.given.thing) {
        Some(thing) => format!("thing {}, {:.3} m away", thing.id, pixel.given.depth),
        None => "nothing".into(),
    };
    format!(
        "{}, {}: light {r:.4} {g:.4} {b:.4}, shown as {} {} {}, {there}",
        at[0], at[1], seen[0], seen[1], seen[2]
    )
}

pub fn run(mut asked: Asked) -> Result<()> {
    if asked.measure.is_some() {
        asked.quality.samples = (1 << 18) - 1; // or it is done long before the time is up
    }
    let desk = Desk::open_in(None::<Folders>, Start::default(), || {});
    let (subject, grade) = subject_from(&desk, asked.scene.as_ref())?;
    let subject = Arc::new(subject);
    desk.log_performance(None);
    let events = EventLoop::with_user_event().build()?;
    let colors = Arc::new(asked.colors(grade.clone(), Output::Srgb, None));
    let mut app = App {
        colors,
        asked,
        desk,
        subject,
        grade,
        output: Output::Srgb,
        bright: Arc::default(),
        news: events.create_proxy(),
        open: None,
        failed: None,
        eye: [0.0, 0.0, 1.0],
        hand: None,
        drags: false,
        read: false,
        ordered: (0, Instant::now()),
        now: (Now::Renders, Instant::now()),
        tally: Tally::default(),
        report: String::new(),
        written: Instant::now(),
        asked_at: VecDeque::new(),
    };
    events.run_app(&mut app)?;
    app.desk.close();
    app.failed.map_or(Ok(()), Err)
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let size = PhysicalSize::new(self.asked.size[0], self.asked.size[1]);
        let look = Window::default_attributes()
            .with_title("Orrastra - picture engine")
            .with_inner_size(size);
        let window = Arc::new(events.create_window(look)?);
        let display = window.display_handle()?.as_raw();
        let card = Arc::new(Card::open_named(Some(display), &self.asked.card)?);
        watch(&card, &self.asked);
        writeln!(self.report, "{}, {}", card.name(), card.driver())?;
        self.desk
            .performance()
            .draws_on(card.name(), card.driver(), card.number());
        let screen = Screen::new(&card, window.clone(), false)?;
        self.bright = screen.may_be_bright();
        self.bright.store(true, Ordering::Relaxed);
        drop(card);
        let news = self.news.clone();
        let tell = move |h| drop(news.send_event(Told::Engine(h))); // fails only when the window is gone
        let renderer = Arc::new(Renderer::start(self.asked.limits, tell)?);
        let (news, mine) = (self.news.clone(), renderer.clone());
        let painter = Painter::start(
            screen,
            move |card: &Arc<Card>| {
                let lay = Lay::new(card)?;
                // what is held of the engine's pictures goes before its hold of the card
                let mut held: (Option<Shown>, OnCard) = (None, mine.use_card(card));
                let mine = mine.clone();
                Ok(move |work: &mut Work, canvas: &Image, (): &()| {
                    let held = &mut held; // all of it belongs in here, not only what is used
                    held.0 = mine.newest();
                    lay.lay(work, held.0.as_ref().map(|s| &*s.image), canvas);
                    Ok(None)
                })
            },
            move |what| drop(news.send_event(Told::Window(what))),
        )?;
        if let Some(rate) = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()) {
            painter.refreshes(rate as f32 / 1e3);
            writeln!(self.report, "screen: {:.0} pictures a second", rate as f32 / 1e3)?;
        }
        self.open = Some(Open {
            painter,
            renderer,
            window,
        });
        self.shows();
        self.order();
        self.now.1 = Instant::now();
        Ok(())
    }

    fn show(&mut self) {
        if self.asked.measure.is_some() {
            self.asked_at.push_back(Instant::now());
        }
        if let Some(open) = &self.open {
            open.painter.show((), open.window.inner_size().into());
        }
    }

    /// Hands the renderer how light is to be shown.
    fn shows(&mut self) {
        let colors = self.asked.colors(self.grade.clone(), self.output, Some(&self.colors));
        self.colors = Arc::new(colors);
        if let Some(open) = &self.open {
            open.renderer.colors(self.colors.clone());
        }
    }

    /// What the letters do.
    fn key(&mut self, key: &str) {
        let grade = self.colors.grade().clone();
        let toggled = |check| if self.asked.check == check { Check::None } else { check };
        match key {
            "v" => {
                let at = views().iter().position(|v| v == grade.view).map_or(0, |i| i + 1);
                self.asked.view = Some(&views()[at % views().len()]);
                println!("{}", views()[at % views().len()].name);
            }
            "e" => self.asked.exposure = Some(grade.exposure + 0.5),
            "d" => self.asked.exposure = Some(grade.exposure - 0.5),
            "h" => {
                self.bright.fetch_not(Ordering::Relaxed);
                return;
            }
            "f" => self.asked.check = toggled(Check::FalseColor),
            "c" => self.asked.check = toggled(Check::Clipping),
            _ => return,
        }
        self.shows();
    }

    fn order(&mut self) {
        let Some(open) = &self.open else { return };
        let size: [u32; 2] = open.window.inner_size().into();
        if size.contains(&0) {
            return; // it is hidden
        }
        let (at, to, [round, up, near]) = (self.asked.from, self.asked.to, self.eye);
        let off: [f64; 3] = std::array::from_fn(|k| at[k] - to[k]);
        let (wide, turn) = (off[0].hypot(off[1]), off[1].atan2(off[0]) + round);
        let (far, tilt) = (wide.hypot(off[2]) * near, (off[2].atan2(wide) + up).clamp(-1.5, 1.5));
        let eye = [
            to[0] + far * tilt.cos() * turn.cos(),
            to[1] + far * tilt.cos() * turn.sin(),
            to[2] + far * tilt.sin(),
        ];
        let order = Order {
            subject: self.subject.clone(),
            view: look(eye, to, 0.45),
            size,
            quality: self.asked.quality,
            follows: Follows::None,
        };
        self.read = false;
        self.ordered = (open.renderer.render(order), Instant::now());
    }

    fn hears(&mut self, heard: Heard) {
        match heard {
            Heard::Shown => {
                self.tally.pictures += 1;
                let newest = self.open.as_ref().and_then(|o| o.renderer.newest());
                if let Some(shown) = newest.filter(|s| s.order == self.ordered.0) {
                    self.tally.first.get_or_insert(self.ordered.1.elapsed().as_secs_f32());
                    if let (None, false, Some(open)) = (&self.asked.measure, self.read, &self.open) {
                        let title = format!("Orrastra - picture engine - {:.0} samples", shown.samples);
                        open.window.set_title(&title);
                    }
                }
            }
            Heard::Ready(after) => {
                let _ = writeln!(self.report, "all programs {:.2} s after the card", after); // into a String: can't fail
            }
            Heard::NotDrawn(..) | Heard::NoRoomToCalm(..) | Heard::Waits => {} // it has no views, and nobody waits beside it
            Heard::Did(done, load, seconds) => {
                self.desk.performance().rendered(Rendered {
                    paths: done.samples,
                    rays: done.samples + done.bounces + done.shadows,
                    works: load.works,
                    took: load.busy,
                    longest: load.longest,
                    waited: load.waited,
                    ready: load.ready,
                    slow: load.slow,
                });
                let t = &mut self.tally;
                t.done = t.done.plus(&done);
                t.load.works += load.works;
                t.load.busy += load.busy;
                t.load.longest = t.load.longest.max(load.longest);
                t.load.longest_other = t.load.longest_other.max(load.longest_other);
                t.load.waited += load.waited;
                t.seconds += seconds;
            }
            Heard::Read(at, _, order, pixels) if order == self.ordered.0 => {
                let newest = self.open.as_ref().and_then(|o| o.renderer.newest());
                if let (Some(open), Some(shown), Some(pixel)) = (&self.open, newest, pixels.first()) {
                    self.read = true;
                    open.window.set_title(&said(at, pixel, &shown.colors, &self.subject));
                }
            }
            Heard::Read(..) => {}
            Heard::Failed(_, why) => self.failed = Some(why),
        }
    }

    /// The measuring run: what comes next, once it is time.
    fn goes_on(&mut self) -> Result<()> {
        let since = self.now.1.elapsed();
        let (rest, turns) = if self.asked.quick { (1, 2) } else { (10, 10) };
        let (long, name) = match self.now.0 {
            Now::Renders => (
                Duration::from_secs_f32(self.asked.minutes * 60.0),
                "one picture, all the time".into(),
            ),
            Now::Rests(_) => (Duration::from_secs(rest), String::new()),
            Now::Moves(i) => (
                Duration::from_millis(500),
                format!("move {} after {rest} s of rest", i + 1),
            ),
            Now::Turns => (Duration::from_secs(turns), "the eye turns with every picture".into()),
            Now::Over => return Ok(()),
        };
        if since < long {
            if self.now.0 == Now::Turns {
                self.eye[0] += 0.002;
                self.order();
            }
            // a long run that is ended early has told what it knew
            if self.written.elapsed() > Duration::from_secs(60) && !name.is_empty() {
                let so_far = self.tally.text(&format!("{name}, {:.0} s so far", since.as_secs_f32()));
                self.write(&so_far)?;
            }
            return Ok(());
        }
        let text = std::mem::take(&mut self.tally).text(&name);
        if !name.is_empty() {
            print!("{text}");
            self.report.push_str(&text);
        }
        let next = match self.now.0 {
            Now::Renders => Now::Rests(0),
            Now::Rests(i) => Now::Moves(i),
            Now::Moves(i) if i < 2 => Now::Rests(i + 1),
            Now::Moves(_) => Now::Turns,
            Now::Turns | Now::Over => Now::Over,
        };
        self.now = (next, Instant::now());
        match next {
            Now::Rests(_) => {
                self.asked_at.clear();
                self.open.iter().for_each(|o| o.renderer.rest());
            }
            Now::Moves(_) => {
                self.eye[0] += 0.1;
                self.order();
            }
            _ => {}
        }
        self.write("")
    }

    /// The report as it is, with what is not over yet.
    fn write(&mut self, so_far: &str) -> Result<()> {
        self.written = Instant::now();
        let to = self.asked.measure.as_ref().context("only when measuring")?;
        let log = self.desk.performance().text();
        std::fs::write(to, format!("{}{so_far}\n{log}", self.report))
            .with_context(|| format!("{} can't be written", to.display()))
    }

    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            open.window.set_visible(false);
        }
    }
}

impl ApplicationHandler<Told> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none()
            && let Err(e) = self.open(events)
        {
            self.failed = Some(e);
            events.exit();
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, told: Told) {
        match told {
            Told::Window(News::Bright(bright)) => {
                self.output = bright.map_or(Output::Srgb, |b| Output::Bright(b.peak));
                let says = match bright {
                    Some(b) => format!(
                        "HDR screen: white {:.0} cd/m2, the brightest {:.1} times that",
                        b.white, b.peak
                    ),
                    None => "ordinary screen".into(),
                };
                println!("{says}");
                let _ = writeln!(self.report, "{says}"); // into a String: can't fail
                self.shows();
            }
            Told::Window(News::Broke(e)) => self.failed = Some(e),
            Told::Window(News::Ready) => {
                if self.asked.measure.is_some()
                    && let Err(e) = self.goes_on()
                {
                    self.failed = Some(e);
                }
                // while it rests nothing is drawn either: a card with a window on it that plays does not fall asleep
                if !matches!(self.now.0, Now::Rests(_)) {
                    self.show();
                }
            }
            Told::Window(News::Shown(at)) => {
                if let Some(asked) = self.asked_at.pop_front() {
                    self.tally
                        .lags
                        .push(at.saturating_duration_since(asked).as_secs_f32() * 1e3);
                }
                if let Some(last) = self.tally.last.replace(at) {
                    let gap = at.saturating_duration_since(last).as_secs_f32() * 1e3;
                    self.tally.gaps.push(gap);
                }
            }
            Told::Window(_) => {}
            Told::Engine(heard) => self.hears(heard),
        }
        if self.failed.is_some() || self.now.0 == Now::Over {
            events.exit();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => return events.exit(),
            WindowEvent::RedrawRequested => return self.show(),
            WindowEvent::Resized(_) => {}
            WindowEvent::KeyboardInput { event, .. } => {
                if let (ElementState::Pressed, Key::Character(key)) = (event.state, &event.logical_key) {
                    self.key(key);
                }
                return;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                if let (Some(open), Some(hand)) = (&self.open, self.hand) {
                    open.renderer.read(hand.map(|x| x.max(0.0) as u32), [1, 1]);
                }
                return;
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.drags = state == ElementState::Pressed;
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let now = [position.x, position.y];
                let last = self.hand.replace(now).unwrap_or(now);
                if !self.drags {
                    return;
                }
                self.eye[0] -= (now[0] - last[0]) * 0.004;
                self.eye[1] += (now[1] - last[1]) * 0.004;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let turns = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
                };
                self.eye[2] = (self.eye[2] * 0.9f64.powf(turns)).clamp(0.01, 100.0);
            }
            _ => return,
        }
        self.order();
        self.show();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let (Now::Rests(_), true) = (self.now.0, self.asked.measure.is_some()) else {
            return events.set_control_flow(ControlFlow::Wait);
        };
        if let Err(e) = self.goes_on() {
            self.failed = Some(e);
            return events.exit();
        }
        match self.now.0 {
            Now::Rests(_) => events.set_control_flow(ControlFlow::wait_duration(Duration::from_millis(20))),
            _ => self.show(),
        }
    }
}
