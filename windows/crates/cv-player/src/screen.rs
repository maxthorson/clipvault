//! Draws a picture into the window's own render pass: from the decoder's
//! brightness and colour planes straight to the pixels that are visible. HDR is
//! turned into ordinary colours on the way.
use crate::{ff::Frame, player::Picture};
use ffmpeg_sys_next::{AV_PIX_FMT_FLAG_RGB, AVChromaLocation, AVColorPrimaries, AVColorRange, AVColorSpace, AVColorTransferCharacteristic as Curve};
use std::sync::{Arc, Weak};

/// Where a picture goes, in pixels of the render target.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placement {
    /// Left, top, width and height of the black box. The picture is fitted inside.
    pub frame: [f32; 4],
    pub radius: f32,
    /// The size of the render target.
    pub target: [f32; 2],
}

pub struct Screen {
    pipeline: wgpu::RenderPipeline, layout: wgpu::BindGroupLayout, sampler: wgpu::Sampler, uniform: wgpu::Buffer,
    planes: Option<Planes>,
    shown: Weak<Picture>,
    linear_target: bool,
}
struct Planes { textures: Vec<wgpu::Texture>, shapes: Vec<Shape>, order: [usize; 3], bind: wgpu::BindGroup }

/// One texture: its size and the bytes of one pixel.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shape { width: u32, height: u32, bytes: u32 }

/// How to read a frame's planes.
struct Reading { shapes: Vec<Shape>, order: [usize; 3], picks: [[f32; 4]; 3], rows: [[f32; 4]; 3], curve: u32, shift: [f32; 2] }

impl Screen {
    pub fn new(device: &wgpu::Device, target: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("clip"), source: wgpu::ShaderSource::Wgsl(include_str!("screen.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
        let texture = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("clip"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, texture), entry(3, texture), entry(4, texture),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("clip"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("clip"), layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("corner"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None, multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("color"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: target, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None, cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("clip"), size: UNIFORM as u64 * 4, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        Screen { pipeline, layout, sampler, uniform, planes: None, shown: Weak::new(), linear_target: target.is_srgb() }
    }

    /// Call before the render pass. The picture is sent to the card only once.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &Arc<Picture>, to: Placement) {
        let Some(read) = Reading::of(&picture.image) else { self.planes = None; return };
        if !std::ptr::eq(self.shown.as_ptr(), Arc::as_ptr(picture)) || self.planes.is_none() {
            self.upload(device, queue, picture, &read);
            self.shown = Arc::downgrade(picture);
        }
        let raw = picture.image.raw();
        let (w, h) = (raw.width as f32, raw.height as f32);
        let sar = raw.sample_aspect_ratio;
        let stretch = if sar.num > 0 && sar.den > 0 { sar.num as f32 / sar.den as f32 } else { 1.0 };
        let mut size = [w * stretch, h];
        if picture.turns % 2 == 1 { size.reverse() }
        let [x, y, width, height] = to.frame;
        let scale = (width / size[0]).min(height / size[1]);
        let mut fit = [size[0] * scale, size[1] * scale];
        // A last black line at the edge is a rounding error, not the picture.
        for (f, whole) in fit.iter_mut().zip([width, height]) { if whole - *f < 1.5 { *f = whole } }
        let place = [x + (width - fit[0]) / 2.0, y + (height - fit[1]) / 2.0, fit[0], fit[1]];
        // The footprint of one screen pixel, in the picture's own direction.
        let across = if picture.turns % 2 == 1 { [fit[1], fit[0]] } else { fit };
        let taps = (w / across[0]).max(h / across[1]).ceil().clamp(1.0, 4.0) as u32;
        let reach = if taps > 1 { [0.5 / across[0], 0.5 / across[1]] } else { [0.0; 2] };

        let mut data = Vec::with_capacity(UNIFORM * 4);
        let mut put = |values: &[f32]| values.iter().for_each(|v| data.extend(v.to_ne_bytes()));
        put(&place);
        put(&to.frame);
        put(&to.target);
        put(&[to.radius, f32::from_bits(picture.turns)]);
        read.picks.iter().chain(&read.rows).for_each(|row| put(row));
        put(&reach);
        put(&[f32::from_bits(taps), f32::from_bits(read.curve)]);
        put(&read.shift);
        put(&[1000.0 / 203.0, f32::from_bits(self.linear_target as u32)]);
        debug_assert_eq!(data.len(), UNIFORM * 4);
        queue.write_buffer(&self.uniform, 0, &data);
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &Picture, read: &Reading) {
        if self.planes.as_ref().is_none_or(|p| p.shapes != read.shapes || p.order != read.order) {
            let textures: Vec<_> = read.shapes.iter().map(|s| device.create_texture(&wgpu::TextureDescriptor {
                label: Some("clip plane"), size: s.extent(), mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: match s.bytes { 1 => wgpu::TextureFormat::R8Unorm, 2 => wgpu::TextureFormat::Rg8Unorm, _ => wgpu::TextureFormat::Rgba8Unorm },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[],
            })).collect();
            let views = read.order.map(|i| textures[i].create_view(&Default::default()));
            let view = |i: usize| wgpu::BindGroupEntry { binding: i as u32 + 2, resource: wgpu::BindingResource::TextureView(&views[i]) };
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("clip"), layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    view(0), view(1), view(2),
                ],
            });
            self.planes = Some(Planes { textures, shapes: read.shapes.clone(), order: read.order, bind });
        }
        for (i, (texture, shape)) in self.planes.as_ref().unwrap().textures.iter().zip(&read.shapes).enumerate() {
            let Some((data, stride)) = picture.image.plane(i, (shape.width * shape.bytes) as usize, shape.height as usize) else { continue };
            queue.write_texture(texture.as_image_copy(), data, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: None }, shape.extent());
        }
    }

    /// Draw what was prepared. This sets its own viewport and keeps the scissor.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, target: [f32; 2]) {
        let Some(planes) = &self.planes else { return };
        pass.set_viewport(0.0, 0.0, target[0], target[1], 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &planes.bind, &[]);
        pass.draw(0..4, 0..1);
    }
}

/// Numbers in the shader's `Look`.
const UNIFORM: usize = 44;

impl Shape { fn extent(self) -> wgpu::Extent3d { wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 } } }

impl Reading {
    fn of(frame: &Frame) -> Option<Self> {
        if !frame.is_drawable() { return None }
        let (raw, layout) = (frame.raw(), frame.layout()?);
        let comps = &layout.comp[..layout.nb_components.min(3) as usize];
        let (w, h) = (raw.width as u32, raw.height as u32);
        let halved = |size: u32, log2: u8| size.div_ceil(1 << log2);
        let mut shapes: Vec<Option<Shape>> = Vec::new();
        let (mut order, mut picks) = ([0; 3], [[0.0; 4]; 3]);
        for (i, c) in comps.iter().enumerate() {
            let plane = c.plane as usize;
            if shapes.len() <= plane { shapes.resize(plane + 1, None) }
            let small = i > 0 && layout.flags & AV_PIX_FMT_FLAG_RGB as u64 == 0;
            let (width, height) = if small { (halved(w, layout.log2_chroma_w), halved(h, layout.log2_chroma_h)) } else { (w, h) };
            shapes[plane] = Some(Shape { width, height, bytes: c.step as u32 });
            order[i] = plane;
            // The number the decoder means, over the largest one of that depth.
            let most = ((1u32 << c.depth) - 1) as f32 * (1u32 << c.shift) as f32;
            let from = c.offset as usize;
            picks[i][from] = 255.0 / most;
            if c.depth > 8 { picks[i][from + 1] = 65280.0 / most }
        }
        let shapes = shapes.into_iter().collect::<Option<Vec<_>>>()?;

        let depth = comps[0].depth;
        let whole = ((1u32 << depth) - 1) as f32;
        let step = (1u32 << (depth - 8)) as f32 / whole;
        let rgb = layout.flags & AV_PIX_FMT_FLAG_RGB as u64 != 0;
        let full = raw.color_range == AVColorRange::AVCOL_RANGE_JPEG || rgb && raw.color_range != AVColorRange::AVCOL_RANGE_MPEG;
        // Brightness times this, plus that. The same for the two colours.
        let (ys, yo) = if full { (1.0, 0.0) } else { (1.0 / (219.0 * step), -16.0 / 219.0) };
        let (cs, co) = if full { (1.0, -128.0 * step) } else { (1.0 / (224.0 * step), -128.0 / 224.0) };
        let wide = raw.color_primaries == AVColorPrimaries::AVCOL_PRI_BT2020;
        let rows = if rgb {
            [[ys, 0.0, 0.0, yo], [0.0, ys, 0.0, yo], [0.0, 0.0, ys, yo]]
        } else {
            let (kr, kb) = match raw.colorspace {
                AVColorSpace::AVCOL_SPC_BT709 => (0.2126, 0.0722),
                AVColorSpace::AVCOL_SPC_BT2020_NCL | AVColorSpace::AVCOL_SPC_BT2020_CL => (0.2627, 0.0593),
                AVColorSpace::AVCOL_SPC_BT470BG | AVColorSpace::AVCOL_SPC_SMPTE170M | AVColorSpace::AVCOL_SPC_FCC => (0.299, 0.114),
                AVColorSpace::AVCOL_SPC_SMPTE240M => (0.212, 0.087),
                // Nothing said: what players assume for the size.
                _ if wide => (0.2627, 0.0593),
                _ if h >= 720 => (0.2126, 0.0722),
                _ => (0.299, 0.114),
            };
            let kg = 1.0 - kr - kb;
            let (r, b) = (2.0 * (1.0 - kr), 2.0 * (1.0 - kb));
            let (cs, co) = if comps.len() == 3 { (cs, co) } else { (0.0, 0.0) };
            let row = |u: f32, v: f32| [ys, u * cs, v * cs, yo + (u + v) * co];
            [row(0.0, r), row(-b * kb / kg, -r * kr / kg), row(b, 0.0)]
        };
        let curve = match raw.color_trc {
            Curve::AVCOL_TRC_SMPTE2084 => 2,
            Curve::AVCOL_TRC_ARIB_STD_B67 => 3,
            _ => wide as u32,
        };
        // Halved colours usually sit on the left pixel of the two, not between them.
        let left = matches!(raw.chroma_location, AVChromaLocation::AVCHROMA_LOC_UNSPECIFIED | AVChromaLocation::AVCHROMA_LOC_LEFT | AVChromaLocation::AVCHROMA_LOC_TOPLEFT);
        let shift = if layout.log2_chroma_w == 1 && !rgb && left { [0.25 / halved(w, 1) as f32, 0.0] } else { [0.0; 2] };
        Some(Reading { shapes, order, picks, rows, curve, shift })
    }
}
