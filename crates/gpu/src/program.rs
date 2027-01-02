// SPDX-License-Identifier: GPL-3.0-or-later
//! Programs that run on the card, from Slang files compiled when Orrastra was built (`crates/slang`).

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::CString;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use ash::vk;

use crate::card::Gone;
use crate::{Card, Format};

/// A Slang file compiled by the build script. Only [`code!`](crate::code) makes one, so nothing but what was built into
/// Orrastra ever runs on the card.
#[derive(Clone, Copy)]
pub struct Code {
    /// Of its file, which tells it apart from all others, also in another build.
    name: &'static str,
    bytes: &'static [u8],
}

impl Code {
    /// # Safety
    /// These bytes come from the Slang compiler.
    pub const unsafe fn new(name: &'static str, bytes: &'static [u8]) -> Code {
        Code { name, bytes }
    }

    /// What one of its programs is called in the file that keeps them.
    pub fn name_of(&self, entry: &str) -> String {
        format!("{} {entry}", self.name)
    }

    /// How long it is. The longer, the longer a driver takes for it.
    pub fn bytes(&self) -> usize {
        self.bytes.len()
    }

    /// Whether a program of this name is in there.
    pub fn has(&self, name: &str) -> bool {
        const PROGRAM: u32 = 15; // in SPIR-V they are all told of near the front
        const SETS_OF_PROGRAMS: u32 = 16;
        let word = |at: usize| {
            let four = self.bytes.get(4 * at..)?.first_chunk()?;
            Some(u32::from_le_bytes(*four))
        };
        let ends = [name.as_bytes(), &[0]].concat();
        let mut at = 5;
        while let Some(head) = word(at) {
            let (kind, words) = (head & 0xffff, (head >> 16) as usize);
            // behind what it is come what kind it is, a number and then its name
            if kind == PROGRAM && self.bytes[4 * (at + 3)..].starts_with(&ends) {
                return true;
            }
            if kind == SETS_OF_PROGRAMS || words == 0 {
                break;
            }
            at += words;
        }
        false
    }
}

/// The compiled `NAME.slang` of this crate, from its build script's [`compile`](../orrastra_slang/fn.compile.html).
#[macro_export]
macro_rules! code {
    ($name:literal) => {{
        const NAME: &str = $name;
        // SAFETY: the build script put Slang's own output there.
        unsafe { $crate::Code::new(NAME, include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv"))) }
    }};
}

/// One program as it was asked for: where its code lies and how long it is, its functions, and how a [`Paint`] draws.
pub(crate) type Asked = (usize, usize, String, Option<(Format, bool, bool)>);

/// Programs a card holds on to, after [`Card::reuse_programs`].
#[derive(Default)]
pub(crate) struct Reused(Mutex<Option<HashMap<Asked, vk::Pipeline>>>);

impl Reused {
    fn there(&self, asked: &Asked) -> Option<vk::Pipeline> {
        let there = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        there.as_ref()?.get(asked).copied()
    }

    /// Takes a program that was just made. Gives whether the card holds it now, and so nobody else may let go of it.
    fn take(&self, asked: Asked, pipeline: vk::Pipeline) -> bool {
        let mut there = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(there) = there.as_mut() else { return false };
        match there.entry(asked) {
            Entry::Vacant(free) => {
                free.insert(pipeline);
                true
            }
            Entry::Occupied(_) => false, // another thread made the same meanwhile
        }
    }

    /// # Safety
    /// The card is done, and no program is left that could be run.
    pub(crate) unsafe fn destroy(&self, device: &ash::Device) {
        let there = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        for pipeline in there.into_iter().flat_map(HashMap::into_values) {
            // SAFETY: promised by the caller.
            unsafe { device.destroy_pipeline(pipeline, None) };
        }
    }
}

impl Card {
    /// From here on a program that was made once is there at once for whoever asks for the same again, and stays until the
    /// card is gone. For tests, which make the same viewer over and over on one card: a software driver takes seconds for it.
    pub fn reuse_programs(&self) {
        let mut there = self.reused.0.lock().unwrap_or_else(PoisonError::into_inner);
        there.get_or_insert_default();
    }
}

/// Works something out, with no picture in mind. Making one takes the card's driver a moment: not on the window's thread.
pub struct Compute {
    card: Arc<Card>,
    pub(crate) pipeline: vk::Pipeline,
    /// The card lets go of it, not this.
    held: bool,
}

/// Draws triangles into an image. Making one takes the card's driver a moment: not on the window's thread.
pub struct Paint {
    card: Arc<Card>,
    pub(crate) pipeline: vk::Pipeline,
    pub(crate) into: Format,
    pub(crate) sorts: bool,
    /// The card lets go of it, not this.
    held: bool,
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
        let asked = (code.bytes.as_ptr().addr(), code.bytes.len(), entry.to_string(), None);
        if let Some(pipeline) = card.reused.there(&asked) {
            let card = card.clone();
            return Ok(Compute {
                card,
                pipeline,
                held: true,
            });
        }
        let kept_as = code.name_of(entry);
        let _alone = card.kept.alone(&kept_as);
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
                card.with_kept(&kept_as, |kept| {
                    card.ask(|d| d.create_compute_pipelines(kept, &info, None).map_err(|(_, e)| e))
                })
            };
            let pipeline = made.with_context(|| format!("the graphics card did not take the program {entry}"))?[0];
            Ok(Compute {
                card: card.clone(),
                pipeline,
                held: card.reused.take(asked, pipeline),
            })
        })
    }
}

impl Paint {
    /// `code` is a compiled Slang file, `corner` and `color` its functions marked `[shader("vertex")]` and
    /// `[shader("fragment")]`. Corners are worked out from their number; there are no vertex buffers.
    pub fn new(card: &Arc<Card>, code: Code, corner: &str, color: &str, how: How) -> Result<Paint> {
        let names = [CString::new(corner)?, CString::new(color)?];
        let functions = format!("{corner} {color}"); // a name in Slang has no space
        let drawn = Some((how.into, how.over, how.sorts));
        let asked = (code.bytes.as_ptr().addr(), code.bytes.len(), functions, drawn);
        if let Some(pipeline) = card.reused.there(&asked) {
            return Ok(Paint {
                card: card.clone(),
                pipeline,
                into: how.into,
                sorts: how.sorts,
                held: true,
            });
        }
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
                held: card.reused.take(asked, pipeline),
            })
        })
    }
}

/// Runs `make` with the code loaded.
fn with_module<T>(card: &Card, code: Code, make: impl FnOnce(vk::ShaderModule) -> Result<T>) -> Result<T> {
    let words: Vec<u32> = bytemuck::allocation::pod_collect_to_vec(code.bytes); // bytes built into the program may lie anywhere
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
        if !self.held {
            self.card.drop_later(Gone::Pipeline(self.pipeline));
        }
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        if !self.held {
            self.card.drop_later(Gone::Pipeline(self.pipeline));
        }
    }
}
