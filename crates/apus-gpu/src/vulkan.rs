use std::ffi::{CStr, CString};
use std::fmt;
use std::mem::size_of;
use std::sync::Arc;

use ash::vk;

use crate::{color_to_f32, AlphaAtlas, GpuFrame, GpuQuad, PhysicalSize, RawWindowHandle};

const QUAD_SPV_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/quad.spv"));

#[derive(Debug)]
pub enum VulkanError {
    Loader(String),
    NoSuitableDevice,
    ZeroSizedSurface,
    UnsupportedPlatform,
    NoMemoryType,
    InvalidAtlasSize { expected: usize, actual: usize },
    Vk { op: &'static str, code: vk::Result },
}

impl fmt::Display for VulkanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VulkanError::Loader(msg) => write!(f, "vulkan loader failed: {msg}"),
            VulkanError::NoSuitableDevice => {
                f.write_str("no Vulkan 1.3+ graphics device with dynamic_rendering & synchronization2")
            }
            VulkanError::ZeroSizedSurface => {
                f.write_str("surface width and height must be non-zero")
            }
            VulkanError::UnsupportedPlatform => {
                f.write_str("window surface creation is unsupported on this target")
            }
            VulkanError::NoMemoryType => f.write_str("no matching Vulkan memory type"),
            VulkanError::InvalidAtlasSize { expected, actual } => {
                write!(f, "alpha atlas byte length {actual} != expected {expected}")
            }
            VulkanError::Vk { op, code } => write!(f, "vulkan `{op}` failed: {code:?}"),
        }
    }
}

impl std::error::Error for VulkanError {}

fn vk_err(op: &'static str) -> impl FnOnce(vk::Result) -> VulkanError {
    move |code| VulkanError::Vk { op, code }
}

#[derive(Clone, Debug)]
pub struct DeviceInfo {
    pub name: String,
    pub api_version: (u32, u32, u32),
    pub discrete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    Presented,
    SkippedMinimized,
}

struct VulkanCore {
    _entry: ash::Entry,
    instance: ash::Instance,
    physical_device: vk::PhysicalDevice,
    memory_properties: vk::PhysicalDeviceMemoryProperties,
    queue_family_index: u32,
    device: ash::Device,
    queue: vk::Queue,
    surface_loader: Option<ash::khr::surface::Instance>,
    #[cfg(windows)]
    win32_surface_loader: Option<ash::khr::win32_surface::Instance>,
    swapchain_loader: Option<ash::khr::swapchain::Device>,
    shader_module: vk::ShaderModule,
    descriptor_set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    sampler: vk::Sampler,
    info: DeviceInfo,
}

impl VulkanCore {
    fn find_memory_type(
        &self,
        type_filter: u32,
        properties: vk::MemoryPropertyFlags,
    ) -> Result<u32, VulkanError> {
        for i in 0..self.memory_properties.memory_type_count {
            let matches_filter = (type_filter & (1 << i)) != 0;
            let flags = self.memory_properties.memory_types[i as usize].property_flags;
            if matches_filter && flags.contains(properties) {
                return Ok(i);
            }
        }
        Err(VulkanError::NoMemoryType)
    }

    fn create_buffer(
        &self,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        memory_flags: vk::MemoryPropertyFlags,
    ) -> Result<GpuBuffer, VulkanError> {
        let info = vk::BufferCreateInfo::default()
            .size(size.max(16))
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: `self.device` is live and `info` has valid parameters.
        let buffer = unsafe { self.device.create_buffer(&info, None) }
            .map_err(vk_err("create_buffer"))?;
        // SAFETY: `buffer` was just created from `self.device`.
        let req = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        let memory_type_index = self.find_memory_type(req.memory_type_bits, memory_flags)?;
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(memory_type_index);
        // SAFETY: `memory_type_index` was validated against `self.memory_properties`.
        let memory = unsafe { self.device.allocate_memory(&alloc, None) }.map_err(|e| {
            // SAFETY: Cleaning up `buffer` after failed allocation.
            unsafe { self.device.destroy_buffer(buffer, None) };
            VulkanError::Vk {
                op: "allocate_memory",
                code: e,
            }
        })?;
        // SAFETY: `buffer` and `memory` belong to `self.device` and satisfy requirements.
        unsafe { self.device.bind_buffer_memory(buffer, memory, 0) }.map_err(|e| {
            // SAFETY: Cleaning up `buffer` and `memory` after bind failure.
            unsafe {
                self.device.destroy_buffer(buffer, None);
                self.device.free_memory(memory, None);
            }
            VulkanError::Vk {
                op: "bind_buffer_memory",
                code: e,
            }
        })?;
        Ok(GpuBuffer {
            buffer,
            memory,
            size: size.max(16),
        })
    }

    fn destroy_buffer(&self, buf: GpuBuffer) {
        // SAFETY: Caller ensures GPU work referencing `buf` has completed.
        unsafe {
            self.device.destroy_buffer(buf.buffer, None);
            self.device.free_memory(buf.memory, None);
        }
    }

    fn create_image_2d(
        &self,
        width: u32,
        height: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<GpuImage, VulkanError> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: `self.device` is live and `width`/`height` are non-zero.
        let image =
            unsafe { self.device.create_image(&info, None) }.map_err(vk_err("create_image"))?;
        // SAFETY: `image` was just created from `self.device`.
        let req = unsafe { self.device.get_image_memory_requirements(image) };
        let memory_type_index =
            self.find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(memory_type_index);
        // SAFETY: `memory_type_index` was validated against `self.memory_properties`.
        let memory = unsafe { self.device.allocate_memory(&alloc, None) }.map_err(|e| {
            // SAFETY: Cleaning up `image` after allocation failure.
            unsafe { self.device.destroy_image(image, None) };
            VulkanError::Vk {
                op: "allocate_memory",
                code: e,
            }
        })?;
        // SAFETY: `image` and `memory` belong to `self.device` and satisfy requirements.
        unsafe { self.device.bind_image_memory(image, memory, 0) }.map_err(|e| {
            // SAFETY: Cleaning up `image` and `memory` after bind failure.
            unsafe {
                self.device.destroy_image(image, None);
                self.device.free_memory(memory, None);
            }
            VulkanError::Vk {
                op: "bind_image_memory",
                code: e,
            }
        })?;
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(color_subresource_range());
        // SAFETY: `image` is bound and `view_info` matches its format.
        let view = unsafe { self.device.create_image_view(&view_info, None) }.map_err(|e| {
            // SAFETY: Cleaning up `image` and `memory` after view failure.
            unsafe {
                self.device.destroy_image(image, None);
                self.device.free_memory(memory, None);
            }
            VulkanError::Vk {
                op: "create_image_view",
                code: e,
            }
        })?;
        Ok(GpuImage {
            image,
            memory,
            view,
            width,
            height,
        })
    }

    fn destroy_image(&self, img: GpuImage) {
        // SAFETY: Caller ensures GPU work referencing `img` has completed.
        unsafe {
            self.device.destroy_image_view(img.view, None);
            self.device.destroy_image(img.image, None);
            self.device.free_memory(img.memory, None);
        }
    }

    fn create_pipeline(&self, color_format: vk::Format) -> Result<vk::Pipeline, VulkanError> {
        let vs_name = CString::new("vs_main").expect("valid cstr");
        let fs_name = CString::new("fs_main").expect("valid cstr");
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.shader_module)
                .name(&vs_name),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.shader_module)
                .name(&fs_name),
        ];

        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let rasterizer = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::CLOCKWISE)
            .line_width(1.0);
        let multisampling = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_attachment = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blending =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachment);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic_state =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        let formats = [color_format];
        let mut rendering_info =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);

        let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering_info)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&rasterizer)
            .multisample_state(&multisampling)
            .color_blend_state(&color_blending)
            .dynamic_state(&dynamic_state)
            .layout(self.pipeline_layout);

        // SAFETY: `self.device`, `self.shader_module`, and `self.pipeline_layout` are valid and
        // `dynamic_rendering` was enabled on device creation.
        let pipelines = unsafe {
            self.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None)
        }
        .map_err(|(_, e)| VulkanError::Vk {
            op: "create_graphics_pipelines",
            code: e,
        })?;
        Ok(pipelines[0])
    }
}

impl Drop for VulkanCore {
    fn drop(&mut self) {
        // SAFETY: All targets hold `Arc<VulkanCore>`, so this runs only after every target has
        // dropped and released its own Vulkan objects.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_sampler(self.sampler, None);
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.descriptor_set_layout, None);
            self.device.destroy_shader_module(self.shader_module, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

struct GpuBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: vk::DeviceSize,
}

struct GpuImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    width: u32,
    height: u32,
}

pub struct VulkanContext {
    core: Arc<VulkanCore>,
    command_pool: vk::CommandPool,
    command_buffer: vk::CommandBuffer,
    fence: vk::Fence,
    descriptor_pool: vk::DescriptorPool,
    descriptor_set: vk::DescriptorSet,
    quad_buffer: GpuBuffer,
    quad_mapped: *mut u8,
    atlas_image: GpuImage,
    atlas_hash: Option<(u32, u32, u64)>,
}

impl VulkanContext {
    pub fn new(enable_window_surface: bool) -> Result<Self, VulkanError> {
        // SAFETY: Loading `vulkan-1.dll` / `libvulkan.so` via `ash::Entry::load`.
        let entry =
            unsafe { ash::Entry::load() }.map_err(|e| VulkanError::Loader(e.to_string()))?;

        let app_name = CString::new("apus").expect("valid cstr");
        let app_info = vk::ApplicationInfo::default()
            .application_name(&app_name)
            .engine_name(&app_name)
            .api_version(vk::API_VERSION_1_3);

        let mut instance_exts: Vec<*const i8> = Vec::new();
        if enable_window_surface {
            instance_exts.push(ash::khr::surface::NAME.as_ptr());
            #[cfg(windows)]
            instance_exts.push(ash::khr::win32_surface::NAME.as_ptr());
        }

        let instance_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&instance_exts);
        // SAFETY: `instance_info` pointers remain valid for the duration of `create_instance`.
        let instance = unsafe { entry.create_instance(&instance_info, None) }
            .map_err(vk_err("create_instance"))?;

        let (physical_device, queue_family_index, info) =
            pick_physical_device(&instance, enable_window_surface)?;
        // SAFETY: `physical_device` came from `instance`.
        let memory_properties =
            unsafe { instance.get_physical_device_memory_properties(physical_device) };

        let queue_priority = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family_index)
            .queue_priorities(&queue_priority)];

        let mut device_exts: Vec<*const i8> = Vec::new();
        if enable_window_surface {
            device_exts.push(ash::khr::swapchain::NAME.as_ptr());
        }

        let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);
        let device_info = vk::DeviceCreateInfo::default()
            .push_next(&mut features13)
            .queue_create_infos(&queue_info)
            .enabled_extension_names(&device_exts);
        // SAFETY: `physical_device` was verified to support Vulkan 1.3 and requested features.
        let device = unsafe { instance.create_device(physical_device, &device_info, None) }
            .map_err(vk_err("create_device"))?;
        // SAFETY: Queue `(queue_family_index, 0)` was requested in `queue_info`.
        let queue = unsafe { device.get_device_queue(queue_family_index, 0) };

        let surface_loader = enable_window_surface
            .then(|| ash::khr::surface::Instance::new(&entry, &instance));
        #[cfg(windows)]
        let win32_surface_loader = enable_window_surface
            .then(|| ash::khr::win32_surface::Instance::new(&entry, &instance));
        let swapchain_loader = enable_window_surface
            .then(|| ash::khr::swapchain::Device::new(&instance, &device));

        let spv_words: Vec<u32> = QUAD_SPV_BYTES
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let shader_info = vk::ShaderModuleCreateInfo::default().code(&spv_words);
        // SAFETY: `spv_words` is valid SPIR-V 1.3 compiled by `naga` at build time.
        let shader_module = unsafe { device.create_shader_module(&shader_info, None) }
            .map_err(vk_err("create_shader_module"))?;

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let set_layout_info =
            vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: `device` is live and `bindings` is valid.
        let descriptor_set_layout =
            unsafe { device.create_descriptor_set_layout(&set_layout_info, None) }
                .map_err(vk_err("create_descriptor_set_layout"))?;

        let push_range = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX)
            .offset(0)
            .size(size_of::<[f32; 2]>() as u32)];
        let set_layouts = [descriptor_set_layout];
        let layout_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_range);
        // SAFETY: `descriptor_set_layout` belongs to `device`.
        let pipeline_layout = unsafe { device.create_pipeline_layout(&layout_info, None) }
            .map_err(vk_err("create_pipeline_layout"))?;

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        // SAFETY: `device` is live.
        let sampler = unsafe { device.create_sampler(&sampler_info, None) }
            .map_err(vk_err("create_sampler"))?;

        let core = Arc::new(VulkanCore {
            _entry: entry,
            instance,
            physical_device,
            memory_properties,
            queue_family_index,
            device,
            queue,
            surface_loader,
            #[cfg(windows)]
            win32_surface_loader,
            swapchain_loader,
            shader_module,
            descriptor_set_layout,
            pipeline_layout,
            sampler,
            info,
        });

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(queue_family_index)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: `core.device` is live.
        let command_pool = unsafe { core.device.create_command_pool(&pool_info, None) }
            .map_err(vk_err("create_command_pool"))?;

        let cb_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: `command_pool` belongs to `core.device`.
        let command_buffer = unsafe { core.device.allocate_command_buffers(&cb_info) }
            .map_err(vk_err("allocate_command_buffers"))?[0];

        let fence_info = vk::FenceCreateInfo::default();
        // SAFETY: `core.device` is live.
        let fence = unsafe { core.device.create_fence(&fence_info, None) }
            .map_err(vk_err("create_fence"))?;

        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: 1,
            },
        ];
        let desc_pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1)
            .pool_sizes(&pool_sizes);
        // SAFETY: `core.device` is live.
        let descriptor_pool =
            unsafe { core.device.create_descriptor_pool(&desc_pool_info, None) }
                .map_err(vk_err("create_descriptor_pool"))?;

        let alloc_set_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(descriptor_pool)
            .set_layouts(&set_layouts);
        // SAFETY: `descriptor_pool` and `set_layouts` belong to `core.device`.
        let descriptor_set = unsafe { core.device.allocate_descriptor_sets(&alloc_set_info) }
            .map_err(vk_err("allocate_descriptor_sets"))?[0];

        let quad_buffer = core.create_buffer(
            (64 * size_of::<GpuQuad>()) as vk::DeviceSize,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        // SAFETY: `quad_buffer.memory` is HOST_VISIBLE | HOST_COHERENT and stays mapped until
        // replaced or dropped in `VulkanContext::drop`.
        let quad_mapped = unsafe {
            core.device
                .map_memory(
                    quad_buffer.memory,
                    0,
                    quad_buffer.size,
                    vk::MemoryMapFlags::empty(),
                )
                .map_err(vk_err("map_memory"))? as *mut u8
        };

        let atlas_image = core.create_image_2d(
            1,
            1,
            vk::Format::R8_UNORM,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        )?;

        let ctx = Self {
            core,
            command_pool,
            command_buffer,
            fence,
            descriptor_pool,
            descriptor_set,
            quad_buffer,
            quad_mapped,
            atlas_image,
            atlas_hash: None,
        };
        ctx.upload_atlas(AlphaAtlas {
            width: 1,
            height: 1,
            pixels: &[0],
        })?;
        ctx.update_descriptors();
        Ok(ctx)
    }

    pub fn device_info(&self) -> &DeviceInfo {
        &self.core.info
    }

    pub fn create_offscreen(&self, size: PhysicalSize) -> Result<OffscreenTarget, VulkanError> {
        if size.width == 0 || size.height == 0 {
            return Err(VulkanError::ZeroSizedSurface);
        }
        let color = self.core.create_image_2d(
            size.width,
            size.height,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
        )?;
        let byte_len = (size.width as vk::DeviceSize) * (size.height as vk::DeviceSize) * 4;
        let readback = self.core.create_buffer(
            byte_len,
            vk::BufferUsageFlags::TRANSFER_DST,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        let pipeline = self.core.create_pipeline(vk::Format::R8G8B8A8_UNORM)?;
        Ok(OffscreenTarget {
            core: Arc::clone(&self.core),
            size,
            color,
            readback,
            pipeline,
        })
    }

    pub fn render_offscreen(
        &mut self,
        target: &OffscreenTarget,
        frame: &GpuFrame<'_>,
    ) -> Result<Vec<u8>, VulkanError> {
        self.prepare_frame_resources(frame)?;

        let device = &self.core.device;
        let cb = self.command_buffer;
        // SAFETY: `cb` is not in flight because every submit waits on `self.fence`.
        unsafe {
            device
                .reset_command_buffer(cb, vk::CommandBufferResetFlags::empty())
                .map_err(vk_err("reset_command_buffer"))?;
            device
                .begin_command_buffer(
                    cb,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(vk_err("begin_command_buffer"))?;
        }

        cmd_transition_image(
            device,
            cb,
            target.color.image,
            ImageTransition {
                old_layout: vk::ImageLayout::UNDEFINED,
                new_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::TOP_OF_PIPE,
                src_access: vk::AccessFlags2::NONE,
                dst_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                dst_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            },
        );

        let extent = vk::Extent2D {
            width: target.size.width,
            height: target.size.height,
        };
        self.record_draw(cb, target.pipeline, target.color.view, extent, frame);

        cmd_transition_image(
            device,
            cb,
            target.color.image,
            ImageTransition {
                old_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                dst_stage: vk::PipelineStageFlags2::COPY,
                dst_access: vk::AccessFlags2::TRANSFER_READ,
            },
        );

        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: target.size.width,
                height: target.size.height,
                depth: 1,
            })];
        // SAFETY: `target.color.image` is in `TRANSFER_SRC_OPTIMAL` and `target.readback` has
        // enough space for `width * height * 4` bytes.
        unsafe {
            device.cmd_copy_image_to_buffer(
                cb,
                target.color.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                target.readback.buffer,
                &region,
            );
            device
                .end_command_buffer(cb)
                .map_err(vk_err("end_command_buffer"))?;
        }

        self.submit_and_wait()?;

        let byte_len = (target.size.width as usize) * (target.size.height as usize) * 4;
        // SAFETY: GPU copy finished (`submit_and_wait`) and `readback.memory` is HOST_VISIBLE |
        // HOST_COHERENT with at least `byte_len` bytes.
        let pixels = unsafe {
            let ptr = device
                .map_memory(
                    target.readback.memory,
                    0,
                    byte_len as vk::DeviceSize,
                    vk::MemoryMapFlags::empty(),
                )
                .map_err(vk_err("map_memory"))? as *const u8;
            let slice = std::slice::from_raw_parts(ptr, byte_len);
            let out = slice.to_vec();
            device.unmap_memory(target.readback.memory);
            out
        };
        Ok(pixels)
    }

    pub fn create_window_target(
        &self,
        handle: RawWindowHandle,
        size: PhysicalSize,
    ) -> Result<WindowTarget, VulkanError> {
        let surface_loader = self
            .core
            .surface_loader
            .as_ref()
            .ok_or(VulkanError::UnsupportedPlatform)?;
        let surface = create_khr_surface(&self.core, handle)?;

        // SAFETY: `surface` was just created from `self.core.instance`.
        let supported = unsafe {
            surface_loader.get_physical_device_surface_support(
                self.core.physical_device,
                self.core.queue_family_index,
                surface,
            )
        }
        .map_err(vk_err("get_physical_device_surface_support"))?;
        if !supported {
            // SAFETY: Cleaning up unsupported `surface`.
            unsafe { surface_loader.destroy_surface(surface, None) };
            return Err(VulkanError::NoSuitableDevice);
        }

        let sem_info = vk::SemaphoreCreateInfo::default();
        // SAFETY: `self.core.device` is live.
        let image_available = unsafe { self.core.device.create_semaphore(&sem_info, None) }
            .map_err(vk_err("create_semaphore"))?;
        // SAFETY: `self.core.device` is live.
        let render_finished = unsafe { self.core.device.create_semaphore(&sem_info, None) }
            .map_err(vk_err("create_semaphore"))?;

        let (state, pipeline) = if size.width == 0 || size.height == 0 {
            (
                SwapchainState::PendingResize {
                    old: None,
                    desired: size,
                },
                None,
            )
        } else {
            let sc = create_swapchain(&self.core, surface, size, vk::SwapchainKHR::null())?;
            let fmt = sc.format;
            let pipe = self.core.create_pipeline(fmt)?;
            (SwapchainState::Ready(sc), Some((fmt, pipe)))
        };

        Ok(WindowTarget {
            core: Arc::clone(&self.core),
            surface,
            state,
            pipeline,
            image_available,
            render_finished,
        })
    }

    pub fn render_window(
        &mut self,
        target: &mut WindowTarget,
        frame: &GpuFrame<'_>,
    ) -> Result<PresentOutcome, VulkanError> {
        if let SwapchainState::PendingResize { desired, .. } = target.state {
            if desired.width == 0 || desired.height == 0 {
                return Ok(PresentOutcome::SkippedMinimized);
            }
            target.recreate(desired)?;
        }

        self.prepare_frame_resources(frame)?;

        let swapchain_loader = self
            .core
            .swapchain_loader
            .as_ref()
            .ok_or(VulkanError::UnsupportedPlatform)?;

        let pipeline = target
            .pipeline
            .map(|(_, p)| p)
            .ok_or(VulkanError::ZeroSizedSurface)?;

        let (swapchain, extent, image, view) = {
            let SwapchainState::Ready(ref sc) = target.state else {
                return Ok(PresentOutcome::SkippedMinimized);
            };
            // SAFETY: `sc.swapchain` and `target.image_available` belong to `self.core.device`.
            let acquire = unsafe {
                swapchain_loader.acquire_next_image(
                    sc.swapchain,
                    u64::MAX,
                    target.image_available,
                    vk::Fence::null(),
                )
            };
            match acquire {
                Ok((idx, _suboptimal)) => (
                    sc.swapchain,
                    sc.extent,
                    sc.images[idx as usize],
                    sc.views[idx as usize],
                ),
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    let size = PhysicalSize {
                        width: sc.extent.width,
                        height: sc.extent.height,
                    };
                    target.mark_pending_resize(size);
                    return Ok(PresentOutcome::SkippedMinimized);
                }
                Err(code) => {
                    return Err(VulkanError::Vk {
                        op: "acquire_next_image",
                        code,
                    });
                }
            }
        };

        let image_index = {
            let SwapchainState::Ready(ref sc) = target.state else {
                unreachable!();
            };
            sc.images
                .iter()
                .position(|&img| img == image)
                .expect("acquired image in swapchain") as u32
        };

        let device = &self.core.device;
        let cb = self.command_buffer;
        // SAFETY: `cb` is not in flight because every submit waits on `self.fence`.
        unsafe {
            device
                .reset_command_buffer(cb, vk::CommandBufferResetFlags::empty())
                .map_err(vk_err("reset_command_buffer"))?;
            device
                .begin_command_buffer(
                    cb,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(vk_err("begin_command_buffer"))?;
        }

        cmd_transition_image(
            device,
            cb,
            image,
            ImageTransition {
                old_layout: vk::ImageLayout::UNDEFINED,
                new_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::NONE,
                dst_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                dst_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            },
        );

        self.record_draw(cb, pipeline, view, extent, frame);

        cmd_transition_image(
            device,
            cb,
            image,
            ImageTransition {
                old_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                new_layout: vk::ImageLayout::PRESENT_SRC_KHR,
                src_stage: vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                src_access: vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                dst_stage: vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                dst_access: vk::AccessFlags2::NONE,
            },
        );

        // SAFETY: Recording completed cleanly.
        unsafe {
            device
                .end_command_buffer(cb)
                .map_err(vk_err("end_command_buffer"))?;
        }

        let wait_sems = [target.image_available];
        let wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let signal_sems = [target.render_finished];
        let cbs = [cb];
        let submit_info = [vk::SubmitInfo::default()
            .wait_semaphores(&wait_sems)
            .wait_dst_stage_mask(&wait_stages)
            .command_buffers(&cbs)
            .signal_semaphores(&signal_sems)];

        // SAFETY: Semaphores, command buffer, and fence belong to `device` and are unsignaled.
        unsafe {
            device
                .reset_fences(&[self.fence])
                .map_err(vk_err("reset_fences"))?;
            device
                .queue_submit(self.core.queue, &submit_info, self.fence)
                .map_err(vk_err("queue_submit"))?;
        }

        let swapchains = [swapchain];
        let indices = [image_index];
        let present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&signal_sems)
            .swapchains(&swapchains)
            .image_indices(&indices);
        // SAFETY: `image_index` was acquired from `swapchain` and rendered before `render_finished`.
        let present = unsafe { swapchain_loader.queue_present(self.core.queue, &present_info) };

        // SAFETY: Wait for frame completion before returning so host buffers can be reused safely.
        unsafe {
            device
                .wait_for_fences(&[self.fence], true, u64::MAX)
                .map_err(vk_err("wait_for_fences"))?;
        }

        match present {
            Ok(false) => Ok(PresentOutcome::Presented),
            Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                target.mark_pending_resize(PhysicalSize {
                    width: extent.width,
                    height: extent.height,
                });
                Ok(PresentOutcome::Presented)
            }
            Err(code) => Err(VulkanError::Vk {
                op: "queue_present",
                code,
            }),
        }
    }

    fn prepare_frame_resources(&mut self, frame: &GpuFrame<'_>) -> Result<(), VulkanError> {
        let mut descriptors_dirty = false;

        let needed_bytes = (frame.quads.len().max(1) * size_of::<GpuQuad>()) as vk::DeviceSize;
        if needed_bytes > self.quad_buffer.size {
            let new_size = needed_bytes.next_power_of_two();
            let new_buf = self.core.create_buffer(
                new_size,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )?;
            // SAFETY: `new_buf.memory` is HOST_VISIBLE | HOST_COHERENT.
            let new_mapped = unsafe {
                self.core
                    .device
                    .map_memory(new_buf.memory, 0, new_buf.size, vk::MemoryMapFlags::empty())
                    .map_err(vk_err("map_memory"))? as *mut u8
            };
            // SAFETY: Old `quad_buffer` is idle and mapped; unmap before destroying.
            unsafe {
                self.core.device.unmap_memory(self.quad_buffer.memory);
            }
            let old = std::mem::replace(&mut self.quad_buffer, new_buf);
            self.quad_mapped = new_mapped;
            self.core.destroy_buffer(old);
            descriptors_dirty = true;
        }

        if !frame.quads.is_empty() {
            let byte_len = std::mem::size_of_val(frame.quads);
            // SAFETY: `self.quad_mapped` is persistently mapped HOST_COHERENT memory with
            // capacity >= `byte_len`, and previous GPU frame has completed.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    frame.quads.as_ptr() as *const u8,
                    self.quad_mapped,
                    byte_len,
                );
            }
        }

        if let Some(atlas) = frame.atlas {
            let expected = (atlas.width as usize) * (atlas.height as usize);
            if atlas.width == 0 || atlas.height == 0 || atlas.pixels.len() != expected {
                return Err(VulkanError::InvalidAtlasSize {
                    expected,
                    actual: atlas.pixels.len(),
                });
            }
            let hash = fnv1a64(atlas.pixels);
            let key = (atlas.width, atlas.height, hash);
            if self.atlas_hash != Some(key) {
                if self.atlas_image.width != atlas.width || self.atlas_image.height != atlas.height
                {
                    let new_img = self.core.create_image_2d(
                        atlas.width,
                        atlas.height,
                        vk::Format::R8_UNORM,
                        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                    )?;
                    let old = std::mem::replace(&mut self.atlas_image, new_img);
                    self.core.destroy_image(old);
                    descriptors_dirty = true;
                }
                self.upload_atlas(atlas)?;
                self.atlas_hash = Some(key);
            }
        }

        if descriptors_dirty {
            self.update_descriptors();
        }
        Ok(())
    }

    fn upload_atlas(&self, atlas: AlphaAtlas<'_>) -> Result<(), VulkanError> {
        let staging = self.core.create_buffer(
            atlas.pixels.len() as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;

        // SAFETY: `staging.memory` is HOST_VISIBLE | HOST_COHERENT and sized for `atlas.pixels`.
        unsafe {
            let ptr = self
                .core
                .device
                .map_memory(
                    staging.memory,
                    0,
                    atlas.pixels.len() as vk::DeviceSize,
                    vk::MemoryMapFlags::empty(),
                )
                .map_err(vk_err("map_memory"))? as *mut u8;
            std::ptr::copy_nonoverlapping(atlas.pixels.as_ptr(), ptr, atlas.pixels.len());
            self.core.device.unmap_memory(staging.memory);
        }

        let device = &self.core.device;
        let cb = self.command_buffer;
        // SAFETY: `cb` is idle because every submit waits on `self.fence`.
        unsafe {
            device
                .reset_command_buffer(cb, vk::CommandBufferResetFlags::empty())
                .map_err(vk_err("reset_command_buffer"))?;
            device
                .begin_command_buffer(
                    cb,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(vk_err("begin_command_buffer"))?;
        }

        cmd_transition_image(
            device,
            cb,
            self.atlas_image.image,
            ImageTransition {
                old_layout: vk::ImageLayout::UNDEFINED,
                new_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::TOP_OF_PIPE,
                src_access: vk::AccessFlags2::NONE,
                dst_stage: vk::PipelineStageFlags2::COPY,
                dst_access: vk::AccessFlags2::TRANSFER_WRITE,
            },
        );

        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: atlas.width,
                height: atlas.height,
                depth: 1,
            })];
        // SAFETY: `atlas_image` is in `TRANSFER_DST_OPTIMAL` and matches `atlas` dimensions.
        unsafe {
            device.cmd_copy_buffer_to_image(
                cb,
                staging.buffer,
                self.atlas_image.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &region,
            );
        }

        cmd_transition_image(
            device,
            cb,
            self.atlas_image.image,
            ImageTransition {
                old_layout: vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                new_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                src_stage: vk::PipelineStageFlags2::COPY,
                src_access: vk::AccessFlags2::TRANSFER_WRITE,
                dst_stage: vk::PipelineStageFlags2::FRAGMENT_SHADER,
                dst_access: vk::AccessFlags2::SHADER_SAMPLED_READ,
            },
        );

        // SAFETY: Recording completed cleanly.
        unsafe {
            device
                .end_command_buffer(cb)
                .map_err(vk_err("end_command_buffer"))?;
        }

        let res = self.submit_and_wait();
        self.core.destroy_buffer(staging);
        res
    }

    fn update_descriptors(&self) {
        let buf_info = [vk::DescriptorBufferInfo::default()
            .buffer(self.quad_buffer.buffer)
            .offset(0)
            .range(vk::WHOLE_SIZE)];
        let img_info = [vk::DescriptorImageInfo::default()
            .image_view(self.atlas_image.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let sampler_info = [vk::DescriptorImageInfo::default().sampler(self.core.sampler)];

        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(self.descriptor_set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&buf_info),
            vk::WriteDescriptorSet::default()
                .dst_set(self.descriptor_set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&img_info),
            vk::WriteDescriptorSet::default()
                .dst_set(self.descriptor_set)
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&sampler_info),
        ];
        // SAFETY: All bound handles are live and not referenced by an in-flight command buffer.
        unsafe { self.core.device.update_descriptor_sets(&writes, &[]) };
    }

    fn record_draw(
        &self,
        cb: vk::CommandBuffer,
        pipeline: vk::Pipeline,
        color_view: vk::ImageView,
        extent: vk::Extent2D,
        frame: &GpuFrame<'_>,
    ) {
        let clear = color_to_f32(frame.clear);
        let attachment = [vk::RenderingAttachmentInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: clear },
            })];
        let rendering_info = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent,
            })
            .layer_count(1)
            .color_attachments(&attachment);

        let viewport = [vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }];
        let scissor = [vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent,
        }];
        let pc = [frame.viewport_width, frame.viewport_height];
        let pc_bytes: [u8; 8] = [
            pc[0].to_le_bytes()[0],
            pc[0].to_le_bytes()[1],
            pc[0].to_le_bytes()[2],
            pc[0].to_le_bytes()[3],
            pc[1].to_le_bytes()[0],
            pc[1].to_le_bytes()[1],
            pc[1].to_le_bytes()[2],
            pc[1].to_le_bytes()[3],
        ];

        let device = &self.core.device;
        // SAFETY: `cb` is recording, `color_view` is in `COLOR_ATTACHMENT_OPTIMAL`, and `pipeline`
        // matches the attachment format and `pipeline_layout`.
        unsafe {
            device.cmd_begin_rendering(cb, &rendering_info);
            device.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline);
            device.cmd_set_viewport(cb, 0, &viewport);
            device.cmd_set_scissor(cb, 0, &scissor);
            device.cmd_bind_descriptor_sets(
                cb,
                vk::PipelineBindPoint::GRAPHICS,
                self.core.pipeline_layout,
                0,
                &[self.descriptor_set],
                &[],
            );
            device.cmd_push_constants(
                cb,
                self.core.pipeline_layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                &pc_bytes,
            );
            if !frame.quads.is_empty() {
                device.cmd_draw(cb, 6, frame.quads.len() as u32, 0, 0);
            }
            device.cmd_end_rendering(cb);
        }
    }

    fn submit_and_wait(&self) -> Result<(), VulkanError> {
        let device = &self.core.device;
        let cbs = [self.command_buffer];
        let submit = [vk::SubmitInfo::default().command_buffers(&cbs)];
        // SAFETY: `self.command_buffer` is ended and `self.fence` is idle.
        unsafe {
            device
                .reset_fences(&[self.fence])
                .map_err(vk_err("reset_fences"))?;
            device
                .queue_submit(self.core.queue, &submit, self.fence)
                .map_err(vk_err("queue_submit"))?;
            device
                .wait_for_fences(&[self.fence], true, u64::MAX)
                .map_err(vk_err("wait_for_fences"))?;
        }
        Ok(())
    }
}

impl Drop for VulkanContext {
    fn drop(&mut self) {
        // SAFETY: Wait idle before destroying context-owned GPU objects.
        unsafe {
            let _ = self.core.device.device_wait_idle();
            self.core.device.destroy_fence(self.fence, None);
            self.core
                .device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.core
                .device
                .destroy_command_pool(self.command_pool, None);
            self.core.device.unmap_memory(self.quad_buffer.memory);
            self.core.device.destroy_buffer(self.quad_buffer.buffer, None);
            self.core.device.free_memory(self.quad_buffer.memory, None);
            self.core.device.destroy_image_view(self.atlas_image.view, None);
            self.core.device.destroy_image(self.atlas_image.image, None);
            self.core.device.free_memory(self.atlas_image.memory, None);
        }
    }
}

pub struct OffscreenTarget {
    core: Arc<VulkanCore>,
    size: PhysicalSize,
    color: GpuImage,
    readback: GpuBuffer,
    pipeline: vk::Pipeline,
}

impl OffscreenTarget {
    pub fn size(&self) -> PhysicalSize {
        self.size
    }
}

impl Drop for OffscreenTarget {
    fn drop(&mut self) {
        // SAFETY: Wait idle before destroying offscreen image, readback buffer, and pipeline.
        unsafe {
            let _ = self.core.device.device_wait_idle();
            self.core.device.destroy_pipeline(self.pipeline, None);
            self.core.device.destroy_image_view(self.color.view, None);
            self.core.device.destroy_image(self.color.image, None);
            self.core.device.free_memory(self.color.memory, None);
            self.core.device.destroy_buffer(self.readback.buffer, None);
            self.core.device.free_memory(self.readback.memory, None);
        }
    }
}

struct SwapchainResources {
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    extent: vk::Extent2D,
    format: vk::Format,
}

enum SwapchainState {
    Ready(SwapchainResources),
    PendingResize {
        old: Option<SwapchainResources>,
        desired: PhysicalSize,
    },
}

pub struct WindowTarget {
    core: Arc<VulkanCore>,
    surface: vk::SurfaceKHR,
    state: SwapchainState,
    pipeline: Option<(vk::Format, vk::Pipeline)>,
    image_available: vk::Semaphore,
    render_finished: vk::Semaphore,
}

impl WindowTarget {
    pub fn resize(&mut self, new_size: PhysicalSize) {
        if let SwapchainState::Ready(ref sc) = self.state {
            if sc.extent.width == new_size.width && sc.extent.height == new_size.height {
                return;
            }
        }
        self.mark_pending_resize(new_size);
    }

    fn mark_pending_resize(&mut self, desired: PhysicalSize) {
        let prev = std::mem::replace(
            &mut self.state,
            SwapchainState::PendingResize { old: None, desired },
        );
        let old = match prev {
            SwapchainState::Ready(sc) => Some(sc),
            SwapchainState::PendingResize { old, .. } => old,
        };
        self.state = SwapchainState::PendingResize { old, desired };
    }

    fn recreate(&mut self, size: PhysicalSize) -> Result<(), VulkanError> {
        let prev = std::mem::replace(
            &mut self.state,
            SwapchainState::PendingResize {
                old: None,
                desired: size,
            },
        );
        let old = match prev {
            SwapchainState::Ready(sc) => Some(sc),
            SwapchainState::PendingResize { old, .. } => old,
        };
        let old_handle = old
            .as_ref()
            .map_or(vk::SwapchainKHR::null(), |sc| sc.swapchain);

        let sc = create_swapchain(&self.core, self.surface, size, old_handle)?;
        if let Some(old_sc) = old {
            self.destroy_swapchain(old_sc);
        }

        let need_new_pipeline = self
            .pipeline
            .is_none_or(|(fmt, _)| fmt != sc.format);
        if need_new_pipeline {
            if let Some((_, old_pipe)) = self.pipeline.take() {
                // SAFETY: Device is idle after `destroy_swapchain` / no in-flight frame.
                unsafe {
                    let _ = self.core.device.device_wait_idle();
                    self.core.device.destroy_pipeline(old_pipe, None);
                }
            }
            let pipe = self.core.create_pipeline(sc.format)?;
            self.pipeline = Some((sc.format, pipe));
        }

        self.state = SwapchainState::Ready(sc);
        Ok(())
    }

    fn destroy_swapchain(&self, sc: SwapchainResources) {
        // SAFETY: Wait idle before destroying swapchain image views and swapchain.
        unsafe {
            let _ = self.core.device.device_wait_idle();
            for v in sc.views {
                self.core.device.destroy_image_view(v, None);
            }
            if let Some(ref loader) = self.core.swapchain_loader {
                loader.destroy_swapchain(sc.swapchain, None);
            }
        }
    }
}

impl Drop for WindowTarget {
    fn drop(&mut self) {
        let prev = std::mem::replace(
            &mut self.state,
            SwapchainState::PendingResize {
                old: None,
                desired: PhysicalSize::default(),
            },
        );
        match prev {
            SwapchainState::Ready(sc) => self.destroy_swapchain(sc),
            SwapchainState::PendingResize { old: Some(sc), .. } => self.destroy_swapchain(sc),
            SwapchainState::PendingResize { old: None, .. } => {}
        }
        // SAFETY: Swapchain has been destroyed and device is idle.
        unsafe {
            let _ = self.core.device.device_wait_idle();
            if let Some((_, pipe)) = self.pipeline.take() {
                self.core.device.destroy_pipeline(pipe, None);
            }
            self.core.device.destroy_semaphore(self.image_available, None);
            self.core.device.destroy_semaphore(self.render_finished, None);
            if let Some(ref loader) = self.core.surface_loader {
                loader.destroy_surface(self.surface, None);
            }
        }
    }
}

fn create_khr_surface(
    core: &VulkanCore,
    handle: RawWindowHandle,
) -> Result<vk::SurfaceKHR, VulkanError> {
    match handle {
        #[cfg(windows)]
        RawWindowHandle::Win32(win32) => {
            let loader = core
                .win32_surface_loader
                .as_ref()
                .ok_or(VulkanError::UnsupportedPlatform)?;
            let info = vk::Win32SurfaceCreateInfoKHR::default()
                .hinstance(win32.hinstance as vk::HINSTANCE)
                .hwnd(win32.hwnd as vk::HWND);
            // SAFETY: Caller passes a live Win32 `HINSTANCE` and `HWND` that outlive the target.
            unsafe { loader.create_win32_surface(&info, None) }
                .map_err(vk_err("create_win32_surface"))
        }
        #[cfg(not(windows))]
        _ => Err(VulkanError::UnsupportedPlatform),
    }
}

fn create_swapchain(
    core: &VulkanCore,
    surface: vk::SurfaceKHR,
    desired: PhysicalSize,
    old_swapchain: vk::SwapchainKHR,
) -> Result<SwapchainResources, VulkanError> {
    let surface_loader = core
        .surface_loader
        .as_ref()
        .ok_or(VulkanError::UnsupportedPlatform)?;
    let swapchain_loader = core
        .swapchain_loader
        .as_ref()
        .ok_or(VulkanError::UnsupportedPlatform)?;

    // SAFETY: `core.physical_device` and `surface` belong to `core.instance`.
    let caps = unsafe {
        surface_loader.get_physical_device_surface_capabilities(core.physical_device, surface)
    }
    .map_err(vk_err("get_physical_device_surface_capabilities"))?;
    // SAFETY: `core.physical_device` and `surface` belong to `core.instance`.
    let formats = unsafe {
        surface_loader.get_physical_device_surface_formats(core.physical_device, surface)
    }
    .map_err(vk_err("get_physical_device_surface_formats"))?;

    let surface_format = formats
        .iter()
        .copied()
        .find(|f| {
            f.format == vk::Format::B8G8R8A8_UNORM
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .or_else(|| {
            formats.iter().copied().find(|f| {
                f.format == vk::Format::R8G8B8A8_UNORM
                    && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
            })
        })
        .unwrap_or(formats[0]);

    let extent = if caps.current_extent.width != u32::MAX {
        caps.current_extent
    } else {
        vk::Extent2D {
            width: desired
                .width
                .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
            height: desired
                .height
                .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
        }
    };
    if extent.width == 0 || extent.height == 0 {
        return Err(VulkanError::ZeroSizedSurface);
    }

    let mut image_count = caps.min_image_count.max(2);
    if caps.max_image_count > 0 && image_count > caps.max_image_count {
        image_count = caps.max_image_count;
    }

    let create_info = vk::SwapchainCreateInfoKHR::default()
        .surface(surface)
        .min_image_count(image_count)
        .image_format(surface_format.format)
        .image_color_space(surface_format.color_space)
        .image_extent(extent)
        .image_array_layers(1)
        .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
        .pre_transform(caps.current_transform)
        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
        .present_mode(vk::PresentModeKHR::FIFO)
        .clipped(true)
        .old_swapchain(old_swapchain);

    // SAFETY: `create_info` parameters were queried from `caps` and `formats`.
    let swapchain = unsafe { swapchain_loader.create_swapchain(&create_info, None) }
        .map_err(vk_err("create_swapchain"))?;
    // SAFETY: `swapchain` was just created.
    let images = unsafe { swapchain_loader.get_swapchain_images(swapchain) }
        .map_err(vk_err("get_swapchain_images"))?;

    let mut views = Vec::with_capacity(images.len());
    for &image in &images {
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(surface_format.format)
            .subresource_range(color_subresource_range());
        // SAFETY: `image` belongs to `swapchain` with `surface_format.format`.
        let view = unsafe { core.device.create_image_view(&view_info, None) }
            .map_err(vk_err("create_image_view"))?;
        views.push(view);
    }

    Ok(SwapchainResources {
        swapchain,
        images,
        views,
        extent,
        format: surface_format.format,
    })
}

fn pick_physical_device(
    instance: &ash::Instance,
    require_swapchain: bool,
) -> Result<(vk::PhysicalDevice, u32, DeviceInfo), VulkanError> {
    // SAFETY: `instance` is valid.
    let devices = unsafe { instance.enumerate_physical_devices() }
        .map_err(vk_err("enumerate_physical_devices"))?;

    let mut best: Option<(u32, vk::PhysicalDevice, u32, DeviceInfo)> = None;
    for pd in devices {
        // SAFETY: `pd` came from `instance`.
        let props = unsafe { instance.get_physical_device_properties(pd) };
        if props.api_version < vk::API_VERSION_1_3 {
            continue;
        }

        let mut features13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut features13);
        // SAFETY: `pd` supports Vulkan 1.3 so `get_physical_device_features2` is core.
        unsafe { instance.get_physical_device_features2(pd, &mut features2) };
        if features13.dynamic_rendering == vk::FALSE || features13.synchronization2 == vk::FALSE {
            continue;
        }

        if require_swapchain {
            // SAFETY: `pd` came from `instance`.
            let exts = unsafe { instance.enumerate_device_extension_properties(pd) }
                .map_err(vk_err("enumerate_device_extension_properties"))?;
            let has_swapchain = exts.iter().any(|e| {
                // SAFETY: `extension_name` is a null-terminated C string provided by Vulkan.
                let name = unsafe { CStr::from_ptr(e.extension_name.as_ptr()) };
                name == ash::khr::swapchain::NAME
            });
            if !has_swapchain {
                continue;
            }
        }

        // SAFETY: `pd` came from `instance`.
        let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        let Some(family_idx) = families
            .iter()
            .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        else {
            continue;
        };

        let score = match props.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 3,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
            _ => 1,
        };
        // SAFETY: `device_name` is a null-terminated C string provided by Vulkan.
        let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let info = DeviceInfo {
            name,
            api_version: (
                vk::api_version_major(props.api_version),
                vk::api_version_minor(props.api_version),
                vk::api_version_patch(props.api_version),
            ),
            discrete: props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU,
        };

        if best.as_ref().is_none_or(|(s, _, _, _)| score > *s) {
            best = Some((score, pd, family_idx as u32, info));
        }
    }

    best.map(|(_, pd, q, info)| (pd, q, info))
        .ok_or(VulkanError::NoSuitableDevice)
}

struct ImageTransition {
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags2,
    src_access: vk::AccessFlags2,
    dst_stage: vk::PipelineStageFlags2,
    dst_access: vk::AccessFlags2,
}

fn cmd_transition_image(
    device: &ash::Device,
    cb: vk::CommandBuffer,
    image: vk::Image,
    t: ImageTransition,
) {
    let barrier = [vk::ImageMemoryBarrier2::default()
        .src_stage_mask(t.src_stage)
        .src_access_mask(t.src_access)
        .dst_stage_mask(t.dst_stage)
        .dst_access_mask(t.dst_access)
        .old_layout(t.old_layout)
        .new_layout(t.new_layout)
        .image(image)
        .subresource_range(color_subresource_range())];
    let dep = vk::DependencyInfo::default().image_memory_barriers(&barrier);
    // SAFETY: `cb` is recording and `synchronization2` was enabled on device creation.
    unsafe { device.cmd_pipeline_barrier2(cb, &dep) };
}

fn color_subresource_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;

    #[test]
    fn offscreen_renders_clear_rounded_rect_and_alpha_mask() {
        let mut ctx = match VulkanContext::new(false) {
            Ok(c) => c,
            Err(VulkanError::Loader(_) | VulkanError::NoSuitableDevice)
                if std::env::var("APUS_REQUIRE_GPU").is_err() =>
            {
                eprintln!("skipping Vulkan offscreen test: no Vulkan 1.3+ device available");
                return;
            }
            Err(err) => panic!("Vulkan 1.3+ device required: {err}"),
        };
        let target = ctx
            .create_offscreen(PhysicalSize {
                width: 64,
                height: 64,
            })
            .unwrap();

        let atlas_pixels = [255u8, 0, 0, 255];
        let quads = [
            GpuQuad::solid_rect(
                Rect {
                    x: 8.0,
                    y: 8.0,
                    w: 48.0,
                    h: 48.0,
                },
                [255, 0, 0, 255],
                12.0,
            ),
            GpuQuad::alpha_mask(
                Rect {
                    x: 24.0,
                    y: 24.0,
                    w: 16.0,
                    h: 16.0,
                },
                [0.0, 0.0, 1.0, 1.0],
                [0, 255, 0, 255],
            ),
        ];
        let pixels = ctx
            .render_offscreen(
                &target,
                &GpuFrame {
                    clear: [10, 20, 30, 255],
                    viewport_width: 64.0,
                    viewport_height: 64.0,
                    quads: &quads,
                    atlas: Some(AlphaAtlas {
                        width: 2,
                        height: 2,
                        pixels: &atlas_pixels,
                    }),
                },
            )
            .unwrap();

        let px = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * 64 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };

        assert_eq!(px(0, 0), [10, 20, 30, 255]);
        assert_eq!(px(8, 8), [10, 20, 30, 255]);
        assert_eq!(px(20, 20), [255, 0, 0, 255]);
        assert_eq!(px(26, 26), [0, 255, 0, 255]);
        assert_eq!(px(38, 26), [255, 0, 0, 255]);
        assert_eq!(px(38, 38), [0, 255, 0, 255]);
    }
}
