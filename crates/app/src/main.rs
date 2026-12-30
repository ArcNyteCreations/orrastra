// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra. For now one window that the graphics card draws into.
//!
//! The window comes from winit, which only opens it: the toolkit for panels, text and input is chosen in stage 1
//! (docs/DECISIONS.md).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod trouble;

use std::sync::Arc;

use anyhow::{Result, anyhow};
use orrastra_gpu::{Card, Format, How, Image, News, Paint, Painter, Screen, Work};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{Window, WindowId};

const GRAY: f32 = 0x2b as f32 / 255.0;

fn main() {
    std::panic::set_hook(Box::new(|what| {
        trouble::tell(&format!("Something in Orrastra broke.\n\n{what}"))
    }));
    if let Err(e) = run() {
        trouble::tell(&format!("{e:#}"));
        std::process::exit(1);
    }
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

struct App {
    news: EventLoopProxy<News>,
    open: Option<Open>,
    failed: Option<anyhow::Error>,
}

struct Open {
    painter: Painter<()>,
    window: Arc<Window>,
    card: Arc<Card>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let look = Window::default_attributes()
            .with_title("Orrastra")
            .with_inner_size(LogicalSize::new(1280, 720));
        let window = Arc::new(events.create_window(look)?);
        let card = Arc::new(Card::open(Some(window.display_handle()?.as_raw()))?);
        window.set_title(&format!("Orrastra - {}", card.name()));
        let screen = Screen::new(&card, window.clone(), false)?;
        let news = self.news.clone();
        let painter = Painter::start(
            card.clone(),
            screen,
            |card| {
                let code = orrastra_gpu::code!("first");
                let how = How {
                    into: Format::Color,
                    over: false,
                    sorts: false,
                };
                let amber = Paint::new(card, code, "corner", "color", how)?;
                Ok(move |work: &mut Work, canvas: &Image, _: &()| {
                    let whole = canvas.size().map(|s| s as f32);
                    let gray = Some([GRAY, GRAY, GRAY, 1.0]);
                    work.paint(canvas, None, gray, |p| p.draw(&amber, &whole, 6, 1));
                    Ok(())
                })
            },
            move |what| {
                let _ = news.send_event(what); // fails only when the window is gone
            },
        )?;
        window.request_redraw();
        self.open = Some(Open { painter, window, card });
        Ok(())
    }

    fn stop(&mut self, events: &ActiveEventLoop, why: anyhow::Error) {
        self.failed.get_or_insert(why); // the first one is the cause
        self.close();
        events.exit();
    }

    /// Lets go of the window while its events still run, as winit wants, and counts what Vulkan's checker saw.
    fn close(&mut self) {
        let Some(Open { painter, window, card }) = self.open.take() else {
            return;
        };
        window.set_visible(false); // the painter may need a moment to stop
        drop((painter, window));
        if card.mistakes() > 0 {
            self.failed
                .get_or_insert(anyhow!("Vulkan's checker found {} mistakes", card.mistakes()));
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
        if let News::Broke(e) = news {
            self.stop(events, e);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &self.open else { return };
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(_) | WindowEvent::RedrawRequested => {
                open.painter.show((), open.window.inner_size().into());
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }
}
