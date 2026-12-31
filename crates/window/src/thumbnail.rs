// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures of the 3D view, kept beside a scene so the person knows it again, and shown in lists.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, ensure};
use orrastra_core::{Desk, Urgency};
use orrastra_gpu::{Buffer, Card, Format, Image, Memory, Work};
use orrastra_ui::{Brush, Draw, Frame, Quad, rect};

/// How large they are, in pixels: twice what lists show, for 4K screens.
pub const SIZE: [u32; 2] = [256, 144];
/// Until one is there, the same picture is drawn again after this time.
const SOON: Duration = Duration::from_millis(100);

pub struct Thumbnail {
    pub size: [u32; 2],
    /// Red, green, blue and alpha.
    pub pixels: Vec<u8>,
}

impl Thumbnail {
    pub fn read(path: &Path) -> Result<Thumbnail> {
        let file = std::io::BufReader::new(fs::File::open(path)?);
        let limits = png::Limits { bytes: 1 << 22 };
        let mut from = png::Decoder::new_with_limits(file, limits).read_info()?;
        let info = from.info();
        let size = [info.width, info.height];
        let is_ours = size.iter().all(|s| (1..=1024).contains(s))
            && (info.color_type, info.bit_depth) == (png::ColorType::Rgba, png::BitDepth::Eight);
        ensure!(is_ours, "it is no small picture of Orrastra's");
        let mut pixels = vec![0; size[0] as usize * size[1] as usize * 4];
        from.next_frame(&mut pixels)?;
        Ok(Thumbnail { size, pixels })
    }

    fn write(&self, path: &Path) -> Result<()> {
        let fresh = path.with_extension("part");
        let mut to = png::Encoder::new(fs::File::create(&fresh)?, self.size[0], self.size[1]);
        to.set_color(png::ColorType::Rgba);
        let mut to = to.write_header()?;
        to.write_image_data(&self.pixels)?;
        to.finish()?;
        Ok(fs::rename(fresh, path)?)
    }
}

/// Asks the thread that draws for one of the 3D view.
pub(crate) struct Wanted {
    /// The folder of the session it is for.
    pub folder: PathBuf,
    pub desk: Desk,
    pub taken: AtomicBool,
}

impl Wanted {
    pub fn is_open(&self) -> bool {
        !self.taken.load(Ordering::Relaxed)
    }
}

/// Takes them, on the thread that draws, and has them written.
pub(crate) struct Taker {
    card: Arc<Card>,
    image: Option<Image>,
    /// What the card is filling, and with which work.
    comes: Option<(Buffer, u64, Arc<Wanted>)>,
}

impl Taker {
    pub fn new(card: &Arc<Card>) -> Taker {
        Taker {
            card: card.clone(),
            image: None,
            comes: None,
        }
    }

    /// Has the one written that the card was filling. Gives a time after which to look again when it is not done yet.
    pub fn collect(&mut self) -> Result<Option<Duration>> {
        let Some((_, number, _)) = &self.comes else {
            return Ok(None);
        };
        if !self.card.wait(*number, Duration::ZERO)? {
            return Ok(Some(SOON));
        }
        if let Some((buffer, _, wanted)) = self.comes.take() {
            let pixels: Vec<u8> = buffer.read();
            // work that was given up on leaves whatever was in that memory
            if pixels.chunks(4).all(|p| p[3] == 255) {
                keep(Thumbnail { size: SIZE, pixels }, &wanted);
            }
        }
        Ok(None)
    }

    /// Begins one. Gives a time after which to collect it.
    pub fn take(&mut self, work: &mut Work, brush: &mut Brush, view: &Image, wanted: &Arc<Wanted>) -> Result<Duration> {
        wanted.taken.store(true, Ordering::Relaxed);
        let image = match &mut self.image {
            Some(image) => image,
            none => none.insert(Image::new(&self.card, SIZE, Format::Color)?),
        };
        // the middle of the view, over all of it
        let [w, h] = SIZE.map(|s| s as f32);
        let [wide, high] = view.size().map(|s| s as f32);
        let much = (w / wide).max(h / high);
        let [wide, high] = [wide * much + 1.0, high * much + 1.0];
        let mut frame = Frame::default();
        // each pixel from several of the view's: the same picture over itself, a little beside it, thinner each time
        const TIMES: usize = 16;
        for i in 0..TIMES {
            let off = |i: usize| (i as f32 + 0.5) / 4.0 - 0.5;
            let r = rect((w - wide) / 2.0 + off(i % 4), (h - high) / 2.0 + off(i / 4), wide, high);
            let quad = Quad::picture(r, 0);
            let color = quad.color.thin(1.0 / (i + 1) as f32);
            frame.quads.push(Quad { color, ..quad });
        }
        frame.draws.push(Draw::Quads(0..TIMES as u32));
        brush.draw(work, image, &frame, &[view])?;
        let buffer = Buffer::new(&self.card, u64::from(SIZE[0]) * u64::from(SIZE[1]) * 4, Memory::Read)?;
        work.take(image, [0, 0], SIZE, &buffer);
        self.comes = Some((buffer, work.number(), wanted.clone()));
        Ok(SOON)
    }
}

fn keep(what: Thumbnail, wanted: &Wanted) {
    let path = wanted.folder.join("picture.png");
    let work = move |_: &Arc<_>| what.write(&path);
    // the session may be closed by now, or the disk full, which others say
    wanted
        .desk
        .jobs()
        .start("", "Small picture", Urgency::Panel, work, drop);
}
