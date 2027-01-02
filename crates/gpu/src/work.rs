// SPDX-License-Identifier: GPL-3.0-or-later
//! Giving the card work: a [`Turns`] hands out [`Work`] to fill, two at a time, so one is prepared while the card does
//! the other.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use ash::vk;
use bytemuck::Pod;

use crate::card::Gone;
use crate::table::TOLD;
use crate::things::Format;
use crate::{Buffer, Card, Compute, Image, Memory, Paint};

const MARKS: u32 = 64; // times taken in one turn, at most
/// So often a turn is kept open for more, at most: see [`Work::keep`].
const KEEPS: u32 = 64;
/// And while what its programs read takes no more bytes than this.
const KEPT: u64 = 4 << 20;
/// Room for that stays with a turn up to so many bytes, and more only as long as a good part of it is used.
const ROOM: u64 = 1 << 20;

/// Hands out [`Work`], one turn after another.
pub struct Turns {
    turns: Vec<Turn>,
    next: usize,
}

/// Buffers that are written anew each turn, and how full each is.
type Fresh = Vec<(Buffer, u64)>;

struct Turn {
    card: Arc<Card>,
    pool: vk::CommandPool,
    first: vk::CommandBuffer,
    commands: vk::CommandBuffer,
    clock: vk::QueryPool,
    marks: Vec<&'static str>,        // what each time taken stands for
    number: Option<u64>,             // while the card may be busy with it
    fresh: Fresh,                    // read by programs
    times: Vec<(&'static str, f32)>, // what the parts took that were here before
    kept: u32,                       // how often it was kept open since it began, and 0 when it isn't
}

impl Turns {
    pub fn new(card: &Arc<Card>) -> Result<Turns> {
        Turns::of(card, 2)
    }

    /// The same, but so many at a time: one is filled while the others wait for the card or run there. Short works need more of
    /// them, or the card has nothing to do until the next one comes.
    pub fn of(card: &Arc<Card>, many: usize) -> Result<Turns> {
        let turns = (0..many.max(2)).map(|_| Turn::new(card));
        Ok(Turns {
            turns: turns.collect::<Result<_>>()?,
            next: 0,
        })
    }

    /// The next turn, empty. Waits while the card is still busy with what this one held before, for `patience` at most;
    /// `None` when it still is. Not for the window's thread.
    pub fn begin(&mut self, patience: Duration) -> Result<Option<Work<'_>>> {
        let last = self.last();
        let now = if self.turns[last].kept > 0 { last } else { self.next };
        let turn = &mut self.turns[now];
        if turn.kept == 0 {
            if !turn.wait(patience)? {
                return Ok(None);
            }
            turn.times = turn.times()?;
            turn.start()?;
            self.next = (now + 1) % self.turns.len();
        }
        let turn = &mut self.turns[now];
        Ok(Some(Work { turn, sent: false }))
    }

    /// Whether [`Turns::begin`] would give a turn at once, after waiting for `patience` at most. With `alone` also the last
    /// one has to be over, so that the card has nothing else of ours.
    pub fn free(&mut self, alone: bool, patience: Duration) -> Result<bool> {
        self.send_kept()?;
        let end = Instant::now().checked_add(patience);
        let many = self.turns.len();
        for i in (0..if alone { many } else { 1 }).map(|i| (self.next + i) % many) {
            let turn = &mut self.turns[i];
            let left = end.map_or(patience, |e| e.saturating_duration_since(Instant::now()));
            if !turn.wait(left)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Waits until the card has done everything handed over so far.
    pub fn finish(&mut self) -> Result<()> {
        self.send_kept()?;
        for turn in &mut self.turns {
            if !turn.wait(Duration::MAX)? {
                bail!("the graphics card did not finish");
            }
        }
        Ok(())
    }

    /// For whoever has nothing to do for a while: the memory that things went to the card through goes back. After [`Turns::finish`].
    pub fn rest(&mut self) {
        let over = self.turns.iter_mut().filter(|turn| turn.number.is_none());
        over.for_each(|turn| turn.fresh.clear());
    }

    /// How long the parts of the last turn took, as [`Work::times`]. After [`Turns::finish`].
    pub fn times(&mut self) -> Result<Vec<(&'static str, f32)>> {
        let last = self.last();
        self.turns[last].times()
    }

    fn last(&self) -> usize {
        (self.next + self.turns.len() - 1) % self.turns.len()
    }

    /// Hands over what [`Work::keep`] left open. For whoever breaks off and rests: an open turn holds back all that is to be freed.
    pub fn send_kept(&mut self) -> Result<()> {
        let last = self.last();
        let turn = &mut self.turns[last];
        if turn.kept == 0 {
            return Ok(());
        }
        Work { turn, sent: false }.send()
    }
}

impl Turn {
    fn new(card: &Arc<Card>) -> Result<Turn> {
        let d = &card.device;
        let mut turn = Turn {
            card: card.clone(),
            pool: vk::CommandPool::null(),
            first: vk::CommandBuffer::null(),
            commands: vk::CommandBuffer::null(),
            clock: vk::QueryPool::null(),
            marks: vec![],
            number: None,
            fresh: vec![],
            times: vec![],
            kept: 0,
        };
        // SAFETY: plain use of the card; `turn` cleans up when a later step fails.
        unsafe {
            let info = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::TRANSIENT)
                .queue_family_index(card.family);
            turn.pool = d.create_command_pool(&info, None)?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_pool(turn.pool)
                .command_buffer_count(2);
            let both = d.allocate_command_buffers(&info)?;
            (turn.first, turn.commands) = (both[0], both[1]);
            if card.tick.is_some() {
                let info = vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(MARKS);
                turn.clock = d.create_query_pool(&info, None)?;
            }
        }
        Ok(turn)
    }

    /// True once the card is done with it.
    fn wait(&mut self, patience: Duration) -> Result<bool> {
        if let Some(number) = self.number {
            let over = self.card.wait(number, patience);
            if !over.context("the graphics card stopped answering")? {
                return Ok(false);
            }
            self.number = None;
        }
        Ok(true)
    }

    /// What the last turn's parts took, in milliseconds.
    fn times(&mut self) -> Result<Vec<(&'static str, f32)>> {
        let (Some(tick), true) = (self.card.tick, self.marks.len() > 1) else {
            return Ok(vec![]);
        };
        let mut at = vec![0u64; self.marks.len()];
        // SAFETY: the card is done with this turn, so all of its marks are written; an unsent one has none.
        unsafe {
            let how = vk::QueryResultFlags::TYPE_64;
            self.card
                .ask(|d| d.get_query_pool_results(self.clock, 0, &mut at, how))?;
        }
        let took = |i: usize| at[i + 1].wrapping_sub(at[i]) as f32 * tick / 1e6;
        Ok((0..at.len() - 1).map(|i| (self.marks[i], took(i))).collect())
    }

    fn start(&mut self) -> Result<()> {
        let d = &self.card.device;
        // A buffer that was too small has a bigger one behind it; only that one is kept.
        let all = &mut self.fresh;
        let used = all.iter().map(|(_, full)| full).sum::<u64>();
        all.drain(..all.len().saturating_sub(1));
        all.retain(|(room, _)| room.bytes() <= ROOM.max(used * 8));
        all.iter_mut().for_each(|(_, full)| *full = 0);
        self.marks.clear();
        self.number = Some(self.card.begin());
        // SAFETY: the card is done with everything of this turn.
        unsafe {
            d.reset_command_pool(self.pool, vk::CommandPoolResetFlags::empty())?;
            if self.clock != vk::QueryPool::null() {
                d.reset_query_pool(self.clock, 0, MARKS);
            }
            let once = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            d.begin_command_buffer(self.commands, &once)?;
            let sets = [self.card.table.set];
            for point in [vk::PipelineBindPoint::COMPUTE, vk::PipelineBindPoint::GRAPHICS] {
                d.cmd_bind_descriptor_sets(self.commands, point, self.card.table.layout, 0, &sets, &[]);
            }
        }
        Ok(())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let (true, Some(number)) = (self.kept > 0, self.number) {
            self.card.forget(number);
        }
        self.card.drop_later(Gone::Turn(self.pool, self.clock));
    }
}

/// One turn being filled. Steps run in order, and each sees what the ones before it wrote. Dropped without
/// [`Work::send`], [`Work::keep`] or [`crate::Screen::show`], it is forgotten.
pub struct Work<'a> {
    turn: &'a mut Turn,
    sent: bool,
}

impl Work<'_> {
    /// How long the parts of an earlier turn took on the card, in milliseconds, by the names given to [`Work::part`].
    /// Nothing in a turn that goes on after [`Work::keep`]: they were given when it began, and would count twice.
    pub fn times(&self) -> &[(&'static str, f32)] {
        match self.turn.kept {
            0 => &self.turn.times,
            _ => &[],
        }
    }

    /// Everything from here to the next part is timed under this name.
    pub fn part(&mut self, name: &'static str) {
        let turn = &mut *self.turn;
        if turn.clock != vk::QueryPool::null() && turn.marks.len() < MARKS as usize {
            // SAFETY: `commands` is being recorded, and this mark was not written since the clock was reset.
            unsafe {
                turn.card.device.cmd_write_timestamp2(
                    turn.commands,
                    vk::PipelineStageFlags2::ALL_COMMANDS,
                    turn.clock,
                    turn.marks.len() as u32,
                );
            }
            turn.marks.push(name);
        }
    }

    /// Writes when the last two parts began into `to`, two numbers of 64 bits, so that a later step of this turn can go by how
    /// long the one between them took. Gives how many nanoseconds one step of this clock is; `None` without a clock.
    ///
    /// # Panics
    /// When they don't fit.
    pub fn clock(&mut self, to: &Buffer, at: u64) -> Option<f32> {
        assert!(at.is_multiple_of(8) && fits(at, 16, to.bytes()));
        let turn = &*self.turn;
        let (tick, first) = (turn.card.tick?, turn.marks.len().checked_sub(2)?);
        // SAFETY: `commands` is being recorded outside any drawing, both times are asked for in it before this, and the buffer
        // lives until this turn is done.
        unsafe {
            turn.card.device.cmd_copy_query_pool_results(
                turn.commands,
                turn.clock,
                first as u32,
                2,
                to.buffer,
                at,
                8,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            );
        }
        self.settle();
        Some(tick)
    }

    /// Puts `what` where programs of this turn can read it, and gives its address.
    pub fn put<T: Pod>(&mut self, what: &[T]) -> Result<u64> {
        let bytes: &[u8] = bytemuck::cast_slice(what);
        let turn = &mut *self.turn;
        make_room(&turn.card, &mut turn.fresh, bytes.len() as u64, Memory::Write)?;
        let (buffer, at) = lay(&mut turn.fresh, bytes);
        Ok(buffer.address() + at)
    }

    /// Copies many things from one buffer: where in it, the buffer each goes to, where in that, and how many bytes. One after the
    /// other with [`Work::copy`], the card would wait for each.
    ///
    /// # Panics
    /// When something doesn't fit.
    pub fn bring<'b>(&mut self, from: &Buffer, all: impl IntoIterator<Item = (u64, &'b Buffer, u64, u64)>) {
        for (from_at, to, to_at, bytes) in all {
            self.copy_only(from, from_at, to, to_at, bytes);
        }
        self.settle();
    }

    /// Puts bytes into a buffer, by way of memory that this turn has anyway. For little.
    ///
    /// # Panics
    /// When they don't fit.
    pub fn write(&mut self, what: &[u8], to: &Buffer, at: u64) -> Result<()> {
        let turn = &mut *self.turn;
        make_room(&turn.card, &mut turn.fresh, what.len() as u64, Memory::Write)?;
        let (from, from_at) = lay(&mut turn.fresh, what);
        let (from, whole) = (from.buffer, from.bytes());
        self.copy_from(from, whole, from_at, to, at, what.len() as u64);
        self.settle();
        Ok(())
    }

    /// Runs a compute program `groups` times. `told` is what it reads as its push constant.
    ///
    /// # Panics
    /// When that is more than the card can do in one step (at least 65,535 each way).
    pub fn compute(&mut self, program: &Compute, told: &impl Pod, groups: [u32; 3]) {
        let most = self.turn.card.groups;
        assert!((0..3).all(|i| groups[i] <= most[i]), "{groups:?} is more than {most:?}");
        self.tell(told);
        let (d, c) = (&self.turn.card.device, self.turn.commands);
        // SAFETY: `commands` is being recorded; the program lives until this turn is done, even when dropped now.
        unsafe {
            d.cmd_bind_pipeline(c, vk::PipelineBindPoint::COMPUTE, program.pipeline);
            d.cmd_dispatch(c, groups[0], groups[1], groups[2]);
        }
        self.settle();
    }

    /// The same, as many times as three numbers of 32 bits at `at` in `groups` say when the card comes to it. Our own programs write
    /// them, and see to it that they are not more than the card can do.
    ///
    /// # Panics
    /// When they are not in the buffer.
    pub fn compute_by(&mut self, program: &Compute, told: &impl Pod, groups: &Buffer, at: u64) {
        self.compute_beside(&[(program, at)], told, groups);
    }

    /// The same for several programs that the card may run side by side, each with where its own three numbers are. None may count on what
    /// another one of them writes.
    ///
    /// # Panics
    /// When the numbers are not in the buffer.
    pub fn compute_beside(&mut self, programs: &[(&Compute, u64)], told: &impl Pod, groups: &Buffer) {
        self.tell(told);
        let (d, c) = (&self.turn.card.device, self.turn.commands);
        for (program, at) in programs {
            assert!(at.is_multiple_of(4) && fits(*at, 12, groups.bytes()));
            // SAFETY: as in `compute`; the buffer lives until this turn is done.
            unsafe {
                d.cmd_bind_pipeline(c, vk::PipelineBindPoint::COMPUTE, program.pipeline);
                d.cmd_dispatch_indirect(c, groups.buffer, *at);
            }
        }
        self.settle();
    }

    /// Draws into an image. `clear` empties it to that color first (and its depth to farthest). `draw` says what.
    ///
    /// # Panics
    /// When `depth` is not [`Format::Depth`], `into` is, or they are not of one size.
    pub fn paint(
        &mut self,
        into: &Image,
        depth: Option<&Image>,
        clear: Option<[f32; 4]>,
        draw: impl FnOnce(&mut Painting),
    ) {
        assert_ne!(into.format, Format::Depth, "colors can't be drawn into it");
        let load = match clear {
            Some(_) => vk::AttachmentLoadOp::CLEAR,
            None => vk::AttachmentLoadOp::LOAD,
        };
        let to = |image: &Image, value| {
            vk::RenderingAttachmentInfo::default()
                .image_view(image.view)
                .image_layout(vk::ImageLayout::GENERAL)
                .load_op(load)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(value)
        };
        let float32 = clear.unwrap_or_default();
        let color = vk::ClearValue {
            color: vk::ClearColorValue { float32 },
        };
        let color = [to(into, color)];
        let [width, height] = into.size();
        let size = vk::Extent2D { width, height };
        let mut info = vk::RenderingInfo::default()
            .render_area(size.into())
            .layer_count(1)
            .color_attachments(&color);
        let sorted = depth.map(|image| {
            assert_eq!((image.format, image.size()), (Format::Depth, into.size()));
            to(image, vk::ClearValue::default()) // 0 is farthest
        });
        if let Some(depth) = &sorted {
            info = info.depth_attachment(depth);
        }
        // SAFETY: `commands` is being recorded, outside any other drawing; the images live until this turn is done.
        unsafe {
            let (d, c) = (&self.turn.card.device, self.turn.commands);
            d.cmd_begin_rendering(c, &info);
        }
        let mut painting = Painting {
            work: self,
            into: into.format,
            sorted: sorted.is_some(),
            size,
        };
        painting.within([0, 0], [width, height]);
        draw(&mut painting);
        // SAFETY: begun just above.
        unsafe { self.turn.card.device.cmd_end_rendering(self.turn.commands) };
        self.settle();
    }

    /// Copies `bytes` from one buffer to another.
    ///
    /// # Panics
    /// When they don't fit.
    pub fn copy(&mut self, from: &Buffer, from_at: u64, to: &Buffer, to_at: u64, bytes: u64) {
        self.copy_only(from, from_at, to, to_at, bytes);
        self.settle();
    }

    fn copy_only(&mut self, from: &Buffer, from_at: u64, to: &Buffer, to_at: u64, bytes: u64) {
        self.copy_from(from.buffer, from.bytes(), from_at, to, to_at, bytes);
    }

    fn copy_from(&mut self, from: vk::Buffer, whole: u64, from_at: u64, to: &Buffer, to_at: u64, bytes: u64) {
        assert!(fits(from_at, bytes, whole) && fits(to_at, bytes, to.bytes()));
        if bytes == 0 {
            return;
        }
        let what = [vk::BufferCopy::default()
            .src_offset(from_at)
            .dst_offset(to_at)
            .size(bytes)];
        // SAFETY: `commands` is being recorded; both buffers live until this turn is done.
        unsafe {
            let (d, c) = (&self.turn.card.device, self.turn.commands);
            d.cmd_copy_buffer(c, from, to.buffer, &what);
        }
    }

    /// Fills part of an image with pixels from a buffer, row by row.
    ///
    /// # Panics
    /// When they don't fit.
    pub fn fill(&mut self, image: &Image, at: [u32; 2], size: [u32; 2], from: &Buffer, from_at: u64) {
        let bytes = u64::from(size[0]) * u64::from(size[1]) * image.format.bytes();
        assert!(fits(from_at, bytes, from.bytes()));
        assert!((0..2).all(|i| fits(at[i].into(), size[i].into(), image.size()[i].into())));
        if bytes == 0 {
            return;
        }
        let what = [part(image, at, size).buffer_offset(from_at)];
        // SAFETY: `commands` is being recorded; both live until this turn is done.
        unsafe {
            let (d, c) = (&self.turn.card.device, self.turn.commands);
            d.cmd_copy_buffer_to_image(c, from.buffer, image.image, vk::ImageLayout::GENERAL, &what);
        }
        self.settle();
    }

    /// Copies part of an image into a buffer, row by row.
    ///
    /// # Panics
    /// When they don't fit.
    pub fn take(&mut self, image: &Image, at: [u32; 2], size: [u32; 2], to: &Buffer) {
        let bytes = u64::from(size[0]) * u64::from(size[1]) * image.format.bytes();
        assert!(bytes <= to.bytes());
        assert!((0..2).all(|i| fits(at[i].into(), size[i].into(), image.size()[i].into())));
        // SAFETY: `commands` is being recorded; both live until this turn is done.
        unsafe {
            let (d, c) = (&self.turn.card.device, self.turn.commands);
            let what = [part(image, at, size)];
            d.cmd_copy_image_to_buffer(c, image.image, vk::ImageLayout::GENERAL, to.buffer, &what);
        }
        self.settle();
    }

    /// Hands the turn to the card. It is done when [`Turns::finish`] or a later [`Turns::begin`] says so.
    pub fn send(self) -> Result<()> {
        // SAFETY: nothing to wait for or to signal.
        unsafe { self.submit(&[], &[]) }
    }

    /// Leaves it open: the next [`Turns::begin`] goes on with this one, so that many small steps go to the card together. Handing over
    /// each alone takes longer than the steps do, above all on a card that saves power. It goes to the card with the next
    /// [`Work::send`], or when someone waits for it.
    pub fn keep(mut self) -> Result<()> {
        let reads = self.turn.fresh.iter().map(|(_, full)| full).sum::<u64>();
        if self.turn.kept == KEEPS || reads > KEPT {
            return self.send(); // what it holds on to adds up
        }
        self.turn.kept += 1;
        self.sent = true;
        Ok(())
    }

    /// # Safety
    /// The semaphores are ours alone, and live until the turn is done.
    pub(crate) unsafe fn submit(mut self, wait: &[vk::Semaphore], signal: &[vk::Semaphore]) -> Result<()> {
        self.part("");
        let turn = &mut *self.turn;
        let number = turn.number.expect("set while it is being filled");
        turn.kept = 0; // also when the card refuses it: nothing can be added to commands that have ended
        // SAFETY: recording was begun by `start`; everything recorded lives until this number is over, see `drop_later`.
        unsafe {
            let d = &turn.card.device;
            d.end_command_buffer(turn.commands)?;
            turn.card
                .submit(number, turn.first, turn.commands, wait, signal)
                .context("the graphics card did not take the work")?;
        }
        self.sent = true;
        Ok(())
    }

    pub fn card(&self) -> &Arc<Card> {
        &self.turn.card
    }

    pub fn number(&self) -> u64 {
        self.turn.number.expect("set while it is being filled")
    }

    pub(crate) fn commands(&self) -> vk::CommandBuffer {
        self.turn.commands
    }

    fn tell(&self, told: &impl Pod) {
        let bytes = bytemuck::bytes_of(told);
        assert!(bytes.len() <= TOLD as usize, "programs are told {TOLD} bytes at most");
        // SAFETY: `commands` is being recorded, and the size was just checked.
        unsafe {
            let (d, c) = (&self.turn.card.device, self.turn.commands);
            d.cmd_push_constants(c, self.turn.card.table.layout, vk::ShaderStageFlags::ALL, 0, bytes);
        }
    }

    /// Lets the next step see what the last one wrote.
    pub(crate) fn settle(&self) {
        let all = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS | vk::PipelineStageFlags2::HOST)
            .dst_access_mask(
                vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE | vk::AccessFlags2::HOST_READ,
            )];
        // SAFETY: `commands` is being recorded, outside any drawing.
        unsafe {
            let info = vk::DependencyInfo::default().memory_barriers(&all);
            self.turn.card.device.cmd_pipeline_barrier2(self.turn.commands, &info);
        }
    }
}

/// Sees that so much more fits in the last of these buffers.
fn make_room(card: &Arc<Card>, all: &mut Fresh, need: u64, memory: Memory) -> Result<()> {
    if !all.last().is_some_and(|(b, full)| b.bytes() - full >= need) {
        let size = all.last().map_or(0, |(b, _)| b.bytes() * 2);
        let size = size.max(need).max(1 << 16).next_power_of_two();
        all.push((Buffer::new(card, size, memory)?, 0));
    }
    Ok(())
}

/// Puts bytes into the last of these buffers. Gives it, and where they are in it.
fn lay<'b>(all: &'b mut Fresh, bytes: &[u8]) -> (&'b Buffer, u64) {
    let (buffer, full) = all.last_mut().expect("someone made room");
    let at = *full;
    buffer.write(at, bytes);
    *full = (at + bytes.len() as u64).next_multiple_of(16).min(buffer.bytes());
    (buffer, at)
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        // of one that was kept open all that came before still counts
        if !self.sent && self.turn.kept == 0 {
            self.turn.marks.clear(); // the card never writes them
            if let Some(number) = self.turn.number.take() {
                self.turn.card.forget(number);
            }
        }
    }
}

/// Drawing into one image, from [`Work::paint`].
pub struct Painting<'a, 'b> {
    work: &'a mut Work<'b>,
    into: Format,
    sorted: bool,
    size: vk::Extent2D,
}

impl Painting<'_, '_> {
    /// Draws `corners` corners (three a triangle), `times` times over.
    ///
    /// # Panics
    /// When the program was made for another kind of image.
    pub fn draw(&mut self, program: &Paint, told: &impl Pod, corners: u32, times: u32) {
        assert_eq!((program.into, program.sorts), (self.into, self.sorted));
        self.work.tell(told);
        let (d, c) = (&self.work.turn.card.device, self.work.turn.commands);
        // SAFETY: inside a drawing; the program lives until this turn is done, even when dropped now.
        unsafe {
            d.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, program.pipeline);
            d.cmd_draw(c, corners, times, 0, 0);
        }
    }

    /// Leaves everything but these rows as it is. Unlike with [`Painting::within`], things stay where they were.
    pub fn only(&mut self, rows: std::ops::Range<u32>) {
        let end = rows.end.min(self.size.height);
        let start = rows.start.min(end);
        let cut = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: start as i32 },
            extent: vk::Extent2D {
                width: self.size.width,
                height: end - start,
            },
        };
        let turn = &self.work.turn;
        // SAFETY: `commands` is being recorded.
        unsafe { turn.card.device.cmd_set_scissor(turn.commands, 0, &[cut]) };
    }

    /// Draws only inside this part of the image from here on; the part is also what programs see as their whole picture.
    pub fn within(&mut self, at: [u32; 2], size: [u32; 2]) {
        let x = at[0].min(self.size.width);
        let y = at[1].min(self.size.height);
        let width = size[0].min(self.size.width - x);
        let height = size[1].min(self.size.height - y);
        let view = vk::Viewport {
            x: x as f32,
            y: y as f32,
            width: width.max(1) as f32,
            height: height.max(1) as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let cut = vk::Rect2D {
            offset: vk::Offset2D {
                x: x as i32,
                y: y as i32,
            },
            extent: vk::Extent2D { width, height },
        };
        let (d, c) = (&self.work.turn.card.device, self.work.turn.commands);
        // SAFETY: inside a drawing, and the part was just fitted to the image.
        unsafe {
            d.cmd_set_viewport(c, 0, &[view]);
            d.cmd_set_scissor(c, 0, &[cut]);
        }
    }
}

fn fits(at: u64, size: u64, whole: u64) -> bool {
    at.checked_add(size).is_some_and(|end| end <= whole)
}

fn part(image: &Image, at: [u32; 2], size: [u32; 2]) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(image.format.aspect())
                .layer_count(1),
        )
        .image_offset(vk::Offset3D {
            x: at[0] as i32,
            y: at[1] as i32,
            z: 0,
        })
        .image_extent(vk::Extent3D {
            width: size[0],
            height: size[1],
            depth: 1,
        })
}

impl Image {
    /// The bytes of every pixel, row by row from the top. Waits for the card, so not for the window's thread.
    pub fn read(&self, turns: &mut Turns) -> Result<Vec<u8>> {
        let bytes = u64::from(self.size()[0]) * u64::from(self.size()[1]) * self.format.bytes();
        let Some(mut work) = turns.begin(Duration::MAX)? else {
            bail!("the graphics card did not finish");
        };
        let to = Buffer::new(work.card(), bytes, Memory::Read)?;
        work.take(self, [0, 0], self.size(), &to);
        work.send()?;
        turns.finish()?;
        Ok(to.read())
    }
}
