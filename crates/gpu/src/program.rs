// SPDX-License-Identifier: GPL-3.0-or-later
//! Programs that run on the card, from Slang files compiled when Orrastra was built (`crates/slang`).

use std::ffi::CString;
use std::sync::Arc;

use anyhow::{Context, Result};
use ash::vk;

use crate::card::Gone;
use crate::{Card, Format};

/// A Slang file compiled by the build script. Only [`code!`](crate::code) makes one, so nothing but what was built into
/// Orrastra ever runs on the card.
#[derive(Clone, Copy)]
pub struct Code(&'static [u8]);

impl Code {
    /// # Safety
    /// These bytes come from the Slang compiler.
    pub const unsafe fn new(bytes: &'static [u8]) -> Code {
        Code(bytes)
    }

    /// Whether a program of this name is in there.
    pub fn has(&self, name: &str) -> bool {
        let ends = [name.as_bytes(), &[0]].concat();
        self.0.windows(ends.len()).any(|bytes| *bytes == *ends)
    }
}

/// The compiled `NAME.slang` of this crate, from its build script's [`compile`](../orrastra_slang/fn.compile.html).
#[macro_export]
macro_rules! code {
    ($name:literal) => {
        // SAFETY: the build script put Slang's own output there.
        unsafe { $crate::Code::new(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv"))) }
    };
}

/// Works something out, with no picture in mind. Making one takes the card's driver a moment: not on the window's thread.
pub struct Compute {
    card: Arc<Card>,
    pub(crate) pipeline: vk::Pipeline,
}

/// Draws triangles into an image. Making one takes the card's driver a moment: not on the window's thread.
pub struct Paint {
    card: Arc<Card>,
    pub(crate) pipeline: vk::Pipeline,
    pub(crate) into: Format,
    pub(crate) sorts: bool,
}

/// How a [`Paint`] draws.
#[derive(Clone, Copy, Debug)]
pub struct How {
    /// The kind of image it draws into.
    pub into: Format,
    /// Colors come multiplied by their alpha and are laid over what is there. Otherwise they replace it.
    pub over: bool,
    /// Draws only what is nearer than what is there (1 is nearest, 0 farthest), and needs an image of [`Format::Depth`].
    pub sorts: bool,
}

impl Compute {
    /// `code` is a compiled Slang file, `entry` one of its functions marked `[shader("compute")]`.
    pub fn new(card: &Arc<Card>, code: Code, entry: &str) -> Result<Compute> {
        let name = CString::new(entry)?;
        let _alone = card.kept.alone(code.0.as_ptr().addr(), entry);
        with_module(card, code, |module| {
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(module)
                .name(&name);
            let info = [vk::ComputePipelineCreateInfo::default()
                .stage(stage)
                .layout(card.table.layout)];
            // SAFETY: the module and the layout live through the call.
            let made = unsafe {
                card.kept
                    .with(|kept| card.ask(|d| d.create_compute_pipelines(kept, &info, None).map_err(|(_, e)| e)))
            };
            let pipeline = made.with_context(|| format!("the graphics card did not take the program {entry}"))?[0];
            Ok(Compute {
                card: card.clone(),
                pipeline,
            })
        })
    }
}

impl Paint {
    /// `code` is a compiled Slang file, `corner` and `color` its functions marked `[shader("vertex")]` and
    /// `[shader("fragment")]`. Corners are worked out from their number; there are no vertex buffers.
    pub fn new(card: &Arc<Card>, code: Code, corner: &str, color: &str, how: How) -> Result<Paint> {
        let names = [CString::new(corner)?, CString::new(color)?];
        with_module(card, code, |module| {
            let stages = [
                (vk::ShaderStageFlags::VERTEX, &names[0]),
                (vk::ShaderStageFlags::FRAGMENT, &names[1]),
            ]
            .map(|(stage, name)| {
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(stage)
                    .module(module)
                    .name(name)
            });
            let vertices = vk::PipelineVertexInputStateCreateInfo::default();
            let triangles =
                vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let one = vk::PipelineViewportStateCreateInfo::default()
                .viewport_count(1)
                .scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default()
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(vk::CullModeFlags::NONE)
                .line_width(1.0);
            let samples =
                vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let depth = vk::PipelineDepthStencilStateCreateInfo::default()
                .depth_test_enable(how.sorts)
                .depth_write_enable(how.sorts)
                .depth_compare_op(vk::CompareOp::GREATER);
            let rest = vk::BlendFactor::ONE_MINUS_SRC_ALPHA;
            let blend = [vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(how.over)
                .src_color_blend_factor(vk::BlendFactor::ONE)
                .dst_color_blend_factor(rest)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(rest)
                .color_write_mask(vk::ColorComponentFlags::RGBA)];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
            let later = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let later = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&later);
            let formats = [how.into.vulkan()];
            let mut into = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
            if how.sorts {
                into = into.depth_attachment_format(Format::Depth.vulkan());
            }
            let info = [vk::GraphicsPipelineCreateInfo::default()
                .stages(&stages)
                .vertex_input_state(&vertices)
                .input_assembly_state(&triangles)
                .viewport_state(&one)
                .rasterization_state(&raster)
                .multisample_state(&samples)
                .depth_stencil_state(&depth)
                .color_blend_state(&blend)
                .dynamic_state(&later)
                .layout(card.table.layout)
                .push_next(&mut into)];
            // SAFETY: everything named lives through the call.
            let made = unsafe {
                card.kept
                    .with(|kept| card.ask(|d| d.create_graphics_pipelines(kept, &info, None).map_err(|(_, e)| e)))
            };
            let pipeline =
                made.with_context(|| format!("the graphics card did not take the program {corner}, {color}"))?[0];
            Ok(Paint {
                card: card.clone(),
                pipeline,
                into: how.into,
                sorts: how.sorts,
            })
        })
    }
}

/// Runs `make` with the code loaded.
fn with_module<T>(card: &Card, Code(code): Code, make: impl FnOnce(vk::ShaderModule) -> Result<T>) -> Result<T> {
    let words: Vec<u32> = bytemuck::allocation::pod_collect_to_vec(code); // bytes built into the program may lie anywhere
    // SAFETY: `Code` is what the Slang compiler made, and the module is destroyed only after its last use.
    unsafe {
        let info = vk::ShaderModuleCreateInfo::default().code(&words);
        let module = card.device.create_shader_module(&info, None)?;
        let made = make(module);
        card.device.destroy_shader_module(module, None);
        made
    }
}

impl Drop for Compute {
    fn drop(&mut self) {
        self.card.drop_later(Gone::Pipeline(self.pipeline));
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        self.card.drop_later(Gone::Pipeline(self.pipeline));
    }
}
