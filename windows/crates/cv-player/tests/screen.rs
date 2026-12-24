//! Colours that go into a clip come out of the window's drawing code.
mod support;
use cv_player::{Output, Picture, Placement, Player, Screen};
use std::{path::PathBuf, process::Command, sync::Arc, time::{Duration, Instant}};

const SIZE: [u32; 2] = [320, 180];

struct Card { device: wgpu::Device, queue: wgpu::Queue }
impl Card {
    fn new() -> Self {
        pollster::block_on(async {
            let adapter = wgpu::Instance::default().request_adapter(&Default::default()).await.unwrap();
            let (device, queue) = adapter.request_device(&Default::default()).await.unwrap();
            Card { device, queue }
        })
    }
    /// Draws into a white target and gives back its pixels.
    fn draw(&self, picture: &Arc<Picture>, format: wgpu::TextureFormat, size: [u32; 2], frame: [f32; 4], radius: f32) -> impl Fn(f32, f32) -> [u8; 3] + use<> {
        let mut screen = Screen::new(&self.device, format);
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None, size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[],
        });
        let target = size.map(|s| s as f32);
        screen.prepare(&self.device, &self.queue, picture, Placement { frame, radius, target });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let view = texture.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            screen.draw(&mut pass, target);
        }
        let stride = (size[0] * 4).next_multiple_of(256);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (stride * size[1]) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } }, extent);
        self.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
        self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buffer.get_mapped_range(..).unwrap().to_vec();
        move |x, y| {
            let at = ((y * size[1] as f32) as u32 * stride + (x * size[0] as f32) as u32 * 4) as usize;
            [data[at], data[at + 1], data[at + 2]]
        }
    }
}

fn clip(name: &str, args: &[&str]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    assert!(Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y"]).args(args).arg(&path).status().unwrap().success());
    path
}
fn first(path: &std::path::Path, player: Player) -> (Arc<Picture>, Player) {
    let mut p = player.with_output(Output::Nowhere);
    p.prepare(1.0, 0.0, false);
    p.load(path);
    let start = Instant::now();
    loop {
        if let Some(picture) = p.update(Instant::now()) { return (picture, p) }
        assert!(start.elapsed() < Duration::from_secs(10) && p.failure().is_empty(), "{:?}", p.failure());
        std::thread::sleep(Duration::from_millis(2));
    }
}
#[track_caller]
fn close(got: [u8; 3], want: [u8; 3], slack: i32) { assert!(got.iter().zip(want).all(|(g, w)| (*g as i32 - w as i32).abs() <= slack), "got {got:?}, wanted {want:?}") }

/// Red, green, blue and grey quarters.
const QUARTERS: &str = "color=c=0xC83214:s=160x90,format=gbrp[a];color=c=0x28B43C:s=160x90,format=gbrp[b];color=c=0x3246D2:s=160x90,format=gbrp[c];color=c=0x808080:s=160x90,format=gbrp[d];[a][b]hstack[x];[c][d]hstack[y];[x][y]vstack";
const WANT: [(f32, f32, [u8; 3]); 4] = [(0.2, 0.2, [200, 50, 20]), (0.8, 0.2, [40, 180, 60]), (0.2, 0.8, [50, 70, 210]), (0.8, 0.8, [128, 128, 128])];

#[test]
fn ordinary_colours_are_exact() {
    let card = Card::new();
    for (name, convert, codec) in [
        ("709.mp4", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv", "libx264"),
        ("601.mp4", "scale=out_color_matrix=bt601:out_range=tv,format=yuv420p,setparams=colorspace=smpte170m:range=tv", "libx264"),
        ("untagged.mp4", "scale=out_color_matrix=bt601:out_range=tv,format=yuv420p", "libx264"),
        ("full.mp4", "scale=out_color_matrix=bt709:out_range=pc,format=yuv420p,setparams=colorspace=bt709:range=pc", "libx264"),
        ("444.mp4", "scale=out_color_matrix=bt709:out_range=tv,format=yuv444p,setparams=colorspace=bt709:range=tv", "libx264"),
        ("ten.mp4", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p10le,setparams=colorspace=bt709:range=tv", "libx265"),
        ("rgb.mkv", "format=gbrp", "libx264rgb"),
    ] {
        let path = clip(name, &["-f", "lavfi", "-t", "0.2", "-i", &format!("{QUARTERS},{convert}"), "-c:v", codec, if codec == "libx265" { "-x265-params" } else { "-qp" }, if codec == "libx265" { "lossless=1:log-level=error" } else { "0" }]);
        for (how, player) in [("card", Player::new(|| {})), ("processor", Player::new(|| {}).without_card())] {
            let (picture, p) = first(&path, player);
            println!("{name} by the {how}: {}", p.decoder().unwrap());
            for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
                let at = card.draw(&picture, format, SIZE, [0.0, 0.0, 320.0, 180.0], 0.0);
                for (x, y, want) in WANT { close(at(x, y), want, 4) }
            }
        }
    }
}

#[test]
fn hdr_becomes_ordinary_colours() {
    let card = Card::new();
    // PQ codes for black, 100, 203 and 1000 nits, ten bits.
    let y = |code: f64| (64.0 + 876.0 * code).round();
    let part = |c: f64| format!("color=black:s=80x180,format=yuv420p10le,lutyuv=y={}:u=512:v=512", y(c));
    let graph = format!("{}[a];{}[b];{}[c];{}[d];[a][b][c][d]hstack=4", part(0.0), part(0.508078), part(0.580689), part(0.751827));
    let path = clip("pq.mp4", &["-f", "lavfi", "-t", "0.2", "-i", &graph, "-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params", "lossless=1:log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited"]);
    let (picture, _p) = first(&path, Player::new(|| {}));
    let at = card.draw(&picture, wgpu::TextureFormat::Rgba8Unorm, SIZE, [0.0, 0.0, 320.0, 180.0], 0.0);
    let steps = [0.12, 0.37, 0.62, 0.87].map(|x| at(x, 0.5));
    println!("black, 100, 203 and 1000 nits: {steps:?}");
    for s in steps { close(s, [s[0]; 3], 2) }
    assert!(steps[0][0] <= 2);
    // Half of HDR's white is the same half of the window's: untouched below the knee.
    close(steps[1], [184; 3], 3);
    assert!((230..245).contains(&steps[2][0]), "ordinary white stays bright");
    assert!(steps[3][0] >= 253, "a bright light is white");
}

#[test]
fn a_tall_or_turned_picture_is_fitted_and_corners_are_round() {
    let card = Card::new();
    let path = clip("tall.mp4", &["-f", "lavfi", "-t", "0.2", "-i", "color=c=0xC83214:s=90x160,format=yuv420p", "-c:v", "libx264", "-qp", "0"]);
    let (picture, p) = first(&path, Player::new(|| {}));
    assert_eq!(p.info().unwrap().size, [90.0, 160.0]);
    let at = card.draw(&picture, wgpu::TextureFormat::Rgba8Unorm, SIZE, [0.0, 0.0, 320.0, 180.0], 30.0);
    assert_eq!(at(0.3, 0.5), [255; 3], "nothing is drawn beside it");
    assert_ne!(at(0.5, 0.5), [255; 3]);

    // Left is red and right is green, then turned a quarter to the right.
    let flat = clip("flat.mp4", &["-f", "lavfi", "-t", "0.2", "-i", "color=c=red:s=160x180[a];color=c=green:s=160x180[b];[a][b]hstack,format=yuv420p", "-c:v", "libx264", "-qp", "0"]);
    let turned = clip("turned.mp4", &["-display_rotation", "-90", "-i", flat.to_str().unwrap(), "-c", "copy"]);
    let (picture, p) = first(&turned, Player::new(|| {}));
    assert_eq!(p.info().unwrap().size, [180.0, 320.0]);
    let at = card.draw(&picture, wgpu::TextureFormat::Rgba8Unorm, [180, 320], [0.0, 0.0, 180.0, 320.0], 40.0);
    let (top, bottom) = (at(0.5, 0.2), at(0.5, 0.8));
    assert!(top[0] > 200 && top[1] < 40 && bottom[0] < 40 && bottom[1] > 90, "top {top:?}, bottom {bottom:?}");
    assert_eq!(at(0.01, 0.01), [255; 3], "the corner is cut");
    assert_ne!(at(0.5, 0.01), [255; 3]);
}
