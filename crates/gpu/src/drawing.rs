// SPDX-License-Identifier: GPL-3.0-or-later
use ash::vk;

use crate::Card;

/// A filled box, in pixels from the top left corner. Colors are red, green, blue as on screen (0 to 255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub color: [u8; 3],
}

/// What to draw: a background and boxes on it. Enough to show that the card, the window and the tests work; the
/// real drawing comes with the window toolkit (stage 1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub background: [u8; 3],
    pub boxes: Vec<Box2>,
}

impl Drawing {
    /// Records the drawing into `view`, whose image is in `COLOR_ATTACHMENT_OPTIMAL` and holds plain (not sRGB) bytes.
    ///
    /// # Safety
    /// `commands` is being recorded, and `view` is an image of `size` that outlives it.
    pub(crate) unsafe fn record(
        &self,
        card: &Card,
        commands: vk::CommandBuffer,
        view: vk::ImageView,
        size: vk::Extent2D,
    ) {
        let all = [vk::RenderingAttachmentInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(value(self.background))];
        let info = vk::RenderingInfo::default()
            .render_area(size.into())
            .layer_count(1)
            .color_attachments(&all);
        // SAFETY: the caller's promise; every box is cut to the image, as Vulkan requires.
        unsafe {
            card.device.cmd_begin_rendering(commands, &info);
            for (area, color) in self.boxes.iter().filter_map(|b| Some((cut(b, size)?, b.color))) {
                let fill = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .clear_value(value(color));
                let area = vk::ClearRect {
                    rect: area,
                    base_array_layer: 0,
                    layer_count: 1,
                };
                card.device.cmd_clear_attachments(commands, &[fill], &[area]);
            }
            card.device.cmd_end_rendering(commands);
        }
    }
}

fn value(color: [u8; 3]) -> vk::ClearValue {
    let [r, g, b] = color.map(|c| f32::from(c) / 255.0);
    vk::ClearValue {
        color: vk::ClearColorValue {
            float32: [r, g, b, 1.0],
        },
    }
}

/// The part of a box that lies inside the image, if any does.
fn cut(b: &Box2, size: vk::Extent2D) -> Option<vk::Rect2D> {
    let span = |at: i32, long: u32, most: u32| {
        let from = i64::from(at).clamp(0, i64::from(most));
        let to = (i64::from(at) + i64::from(long)).clamp(0, i64::from(most));
        (to > from).then_some((from as i32, (to - from) as u32))
    };
    let (x, width) = span(b.at[0], b.size[0], size.width)?;
    let (y, height) = span(b.at[1], b.size[1], size.height)?;
    Some(vk::Rect2D {
        offset: vk::Offset2D { x, y },
        extent: vk::Extent2D { width, height },
    })
}

/// Moves an image from one layout to another, waiting for everything before it.
///
/// # Safety
/// `commands` is being recorded, and `image` outlives it and is in layout `from` when it runs.
pub(crate) unsafe fn turn(
    card: &Card,
    commands: vk::CommandBuffer,
    image: vk::Image,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    let change = [vk::ImageMemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
        .old_layout(from)
        .new_layout(to)
        .image(image)
        .subresource_range(WHOLE)];
    // SAFETY: the caller's promise.
    unsafe {
        card.device
            .cmd_pipeline_barrier2(commands, &vk::DependencyInfo::default().image_memory_barriers(&change))
    }
}

pub(crate) const WHOLE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};
