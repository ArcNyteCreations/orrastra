// SPDX-License-Identifier: GPL-3.0-or-later
//! Orrastra. For now one window that the graphics card draws into.
//!
//! The window comes from winit, which only opens it: the toolkit for panels, text and input is chosen in stage 1
//! (docs/DECISIONS.md), and the drawing in `orrastra-gpu` works with either.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod trouble;

use std::sync::Arc;

use anyhow::Result;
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
    open: Option<(Arc<Window>, Screen<Window>)>,
    failed: Option<anyhow::Error>,
}

impl App {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let look = Window::default_attributes()
            .with_title("Orrastra")
            .with_inner_size(LogicalSize::new(1280, 720));
        let window = Arc::new(events.create_window(look)?);
        let card = Arc::new(Card::open(Some(window.display_handle()?.as_raw()))?);
        window.set_title(&format!("Orrastra - {}", card.name()));
        let screen = Screen::new(card, window.clone())?;
        window.request_redraw();
        self.open = Some((window, screen));
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        let Some((window, screen)) = &mut self.open else {
            return Ok(());
        };
        let size = window.inner_size();
        screen.draw(&first_drawing(size.width, size.height), size.width, size.height)
    }

    fn check(&mut self, events: &ActiveEventLoop, did: Result<()>) {
        if let Err(e) = did {
            self.failed = Some(e);
            events.exit();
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
                if let Some((window, _)) = &self.open {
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
