// SPDX-License-Identifier: GPL-3.0-or-later
//! The window of the cutting test. It only passes on what the hand does; `tool.rs` decides what that means.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use orrastra_cutting::look::{Look, Shown};
use orrastra_cutting::marks::Letters;
use orrastra_cutting::measure::{REPORT, measure, report, shown};
use orrastra_cutting::tool::{Button, Held, Key, Tool};
use orrastra_gpu::{Card, Checker, Image, News, Painter, Screen, Work};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as Pressed, ModifiersState, NamedKey};
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{Window, WindowId};

#[path = "../../app/src/trouble.rs"]
mod trouble; // the same message box

fn main() {
    let mut words = std::env::args_os().skip(1);
    let measures = words.next().is_some_and(|w| w == "--measure");
    let folder = words.next().map_or_else(|| ".".into(), PathBuf::from);
    let size = words.next().map(|w| w.to_string_lossy().into_owned());
    // The measuring run writes what went wrong into its report; a window that has to close says it in a box.
    let into = measures.then(|| folder.clone());
    let tell = move |why: &str| match &into {
        Some(folder) if report(folder, &format!("The measuring run stopped: {why}\n")).is_ok() => eprintln!("{why}"),
        _ => trouble::tell(why),
    };
    let broke = tell.clone();
    std::panic::set_hook(Box::new(move |what| {
        broke(&format!("Something in the cutting test broke.\n\n{what}"))
    }));
    let did = if measures { run_measure(&folder, size) } else { run() };
    if let Err(e) = did {
        tell(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run_measure(folder: &Path, size: Option<String>) -> Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("{} can't be made", folder.display()))?;
    let _ = std::fs::remove_file(folder.join(REPORT)); // an older run's; most often there is none
    let sizes = match size {
        Some(size) => {
            let sides = size
                .split_once('x')
                .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
            vec![sides.with_context(|| format!("{size} is not a size like 1920x1080"))?]
        }
        None => vec![[2560, 1440], [3840, 2160]],
    };
    measure(folder, &sizes)
}

fn run() -> Result<()> {
    let events = EventLoop::with_user_event().build()?;
    let mut app = App {
        news: events.create_proxy(),
        open: None,
        failed: None,
    };
    events.run_app(&mut app)?;
    app.failed.map_or(Ok(()), Err)
}

/// What the drawing thread is handed: a picture, and when the hand moved, if this is the first to show that.
type Asked = (Shown, Option<Instant>);

/// Told by the drawing thread, for the corner of the window.
#[derive(Default)]
struct Speed {
    /// From the hand's move to the card being done with its picture, in the last two seconds.
    waits: Mutex<Vec<(Instant, f32)>>,
    unfinished: AtomicU32,
}

struct Open {
    painter: Painter<Asked>,
    window: Arc<Window>,
    /// The graphics card's name.
    card: String,
    checker: Checker,
    tool: Tool,
    letters: Letters,
    speed: Arc<Speed>,
    /// The first move that no picture shows yet.
    asked: Option<Instant>,
    /// When the numbers in the corner were last written.
    said: Option<Instant>,
}

impl Open {
    fn show(&mut self) {
        let size = self.window.inner_size();
        self.tool.camera.size = [size.width.max(1) as f32, size.height.max(1) as f32];
        // numbers that change with every picture can't be read, and flicker
        if self.said.is_none_or(|s| s.elapsed() > Duration::from_millis(500)) {
            self.tool.news = self.speed();
            self.said = Some(Instant::now());
        }
        self.painter
            .show((shown(&self.tool, &self.letters), self.asked), size.into());
    }

    fn speed(&self) -> String {
        let mut waits = self.speed.waits.lock().unwrap_or_else(PoisonError::into_inner);
        waits.retain(|w| w.0.elapsed() < Duration::from_secs(2));
        if waits.is_empty() {
            return self.card.clone();
        }
        let sum: f32 = waits.iter().map(|w| w.1).sum();
        let worst = waits.iter().fold(0.0f32, |a, w| a.max(w.1));
        format!("Hand to picture: {:.1} ms, worst {worst:.1}", sum / waits.len() as f32)
    }
}

struct App {
    news: EventLoopProxy<News>,
    open: Option<Open>,
    failed: Option<anyhow::Error>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let look = Window::default_attributes()
            .with_title("Orrastra - cutting test")
            .with_inner_size(LogicalSize::new(1440, 860));
        let window = Arc::new(events.create_window(look)?);
        let card = Arc::new(Card::open(Some(window.display_handle()?.as_raw()))?);
        window.set_title(&format!("Orrastra - cutting test - {}", card.name()));
        let screen = Screen::new(&card, window.clone(), false)?;
        let (name, checker) = (card.name().to_owned(), card.checker());
        drop(card); // the painter has it, and opens another when it is lost
        let unit = window.scale_factor() as f32;
        let letters = Letters::new(14.0 * unit)?;
        let (mine, news) = (Letters::new(14.0 * unit)?, self.news.clone());
        let speed = Arc::<Speed>::default();
        let told = speed.clone();
        let painter = Painter::start(
            screen,
            move |card| {
                let (mut look, told) = (Look::new(card, &mine)?, told.clone());
                let mut free = Instant::now(); // when the card will have done all it was given
                Ok(move |work: &mut Work, canvas: &Image, (shown, asked): &Asked| {
                    // the times read back belong to an earlier picture much like this one, which starts when the card is free
                    let card: f32 = work.times().iter().map(|t| t.1).sum();
                    free = free.max(Instant::now()) + Duration::from_secs_f32(card / 1e3);
                    if let Some(asked) = asked {
                        let wait = free.duration_since(*asked).as_secs_f32() * 1e3;
                        let mut waits = told.waits.lock().unwrap_or_else(PoisonError::into_inner);
                        waits.push((Instant::now(), wait));
                    }
                    look.draw(work, canvas, shown)?;
                    told.unfinished.store(u32::from(!look.finished()), Ordering::Relaxed);
                    Ok(None)
                })
            },
            move |what| {
                let _ = news.send_event(what); // fails only when the window is gone
            },
        )?;
        let size = window.inner_size();
        let tool = Tool::new([size.width as f32, size.height as f32], unit);
        self.open = Some(Open {
            painter,
            window,
            card: name,
            checker,
            tool,
            letters,
            speed,
            asked: None,
            said: None,
        });
        Ok(())
    }

    fn stop(&mut self, events: &ActiveEventLoop, why: anyhow::Error) {
        self.failed.get_or_insert(why); // the first one is the cause
        self.close();
        events.exit();
    }

    /// Lets go of the window while its events still run, as winit wants, and counts what Vulkan's checker saw.
    fn close(&mut self) {
        let Some(Open {
            painter,
            window,
            checker,
            ..
        }) = self.open.take()
        else {
            return;
        };
        window.set_visible(false); // the painter may need a moment to stop
        drop((painter, window));
        if checker.mistakes() > 0 {
            self.failed
                .get_or_insert(anyhow!("Vulkan's checker found {} mistakes", checker.mistakes()));
        }
    }
}

impl ApplicationHandler<News> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none()
            && let Err(e) = self.open(events)
        {
            self.stop(events, e);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, news: News) {
        match (news, &mut self.open) {
            (News::Broke(e), _) => self.stop(events, e),
            // it took the newest picture: go on while there are more rays to add
            (News::Ready, Some(open)) => {
                if open.asked.take().is_some() || open.speed.unfinished.load(Ordering::Relaxed) != 0 {
                    open.window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        let tool = &mut open.tool;
        match event {
            WindowEvent::CloseRequested => return events.exit(),
            WindowEvent::RedrawRequested => return open.show(),
            WindowEvent::Resized(_) => {}
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => tool.unit = scale_factor as f32,
            WindowEvent::CursorMoved { position, .. } => tool.moved([position.x as f32, position.y as f32]),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    _ => return,
                };
                match state {
                    ElementState::Pressed => tool.pressed(button),
                    ElementState::Released => tool.released(button),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => tool.wheel(match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
            }),
            WindowEvent::ModifiersChanged(now) => {
                let now = now.state();
                tool.held = Held {
                    shift: now.shift_key(),
                    alt: now.alt_key(),
                    ctrl: now.contains(ModifiersState::CONTROL),
                };
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let held = tool.held;
                let key = match event.logical_key.as_ref() {
                    Pressed::Named(NamedKey::Escape) => Key::Escape,
                    Pressed::Named(NamedKey::Enter) => Key::Enter,
                    Pressed::Named(NamedKey::Delete) => Key::Remove,
                    Pressed::Named(NamedKey::Backspace) => Key::Back,
                    Pressed::Character(c) if held.ctrl && c.eq_ignore_ascii_case("z") => {
                        if held.shift {
                            Key::Redo
                        } else {
                            Key::Undo
                        }
                    }
                    Pressed::Character(c) => match c.chars().next() {
                        Some(c) => Key::Letter(c),
                        None => return,
                    },
                    _ => return,
                };
                tool.key(key);
            }
            _ => return,
        }
        open.asked.get_or_insert_with(Instant::now);
        open.window.request_redraw();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }
}
