// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra. For now one window that the graphics card draws into.
//!
//! The window comes from winit, which only opens it: the toolkit for panels, text and input is chosen in stage 1
//! (docs/DECISIONS.md).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod trouble;

use std::sync::Arc;

use anyhow::{Result, anyhow};
use orrastra_gpu::{Box2, Card, Drawing, Screen};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{Window, WindowId};

const GRAY: [u8; 3] = [0x2b, 0x2b, 0x2b];
const AMBER: [u8; 3] = [0xf5, 0xa8, 0x2e];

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
    let mut app = App::default();
    EventLoop::new()?.run_app(&mut app)?;
    app.failed.map_or(Ok(()), Err)
}

#[derive(Default)]
struct App {
    open: Option<Open>,
    failed: Option<anyhow::Error>,
}

struct Open {
    screen: Screen<Window>,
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
        let screen = Screen::new(card.clone(), window.clone())?;
        window.request_redraw();
        self.open = Some(Open { screen, window, card });
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        let Some(Open { screen, window, .. }) = &mut self.open else {
            return Ok(());
        };
        let size = window.inner_size();
        if !screen.draw(&first_drawing(size.width, size.height), size.width, size.height)? {
            window.request_redraw();
        }
        Ok(())
    }

    fn check(&mut self, events: &ActiveEventLoop, did: Result<()>) {
        if let Err(e) = did {
            self.failed.get_or_insert(e); // the first one is the cause
            self.close();
            events.exit();
        }
    }

    /// Lets go of the window while its events still run, as winit wants, and counts what Vulkan's checker saw.
    fn close(&mut self) {
        let Some(Open { screen, window, card }) = self.open.take() else {
            return;
        };
        drop((screen, window));
        if card.mistakes() > 0 {
            self.failed
                .get_or_insert(anyhow!("Vulkan's checker found {} mistakes", card.mistakes()));
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_none() {
            let did = self.open(events);
            self.check(events, did);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(_) => {
                if let Some(Open { window, .. }) = &self.open {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let did = self.draw();
                self.check(events, did);
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.close();
    }
}

/// An amber box in the middle of the gray, a quarter of the window's shorter side: proof that the card draws and
/// follows the window's size.
fn first_drawing(width: u32, height: u32) -> Drawing {
    let side = width.min(height) / 4;
    let at = [(width - side) / 2, (height - side) / 2].map(|x| x as i32);
    Drawing {
        background: GRAY,
        boxes: vec![Box2 {
            at,
            size: [side, side],
            color: AMBER,
        }],
    }
}
