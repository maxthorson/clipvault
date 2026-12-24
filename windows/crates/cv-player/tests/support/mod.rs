//! Clips made for the tests by the `ffmpeg` on this computer, which must have
//! x264, x265 and SVT-AV1. The picture carries its own frame number as 14 black
//! and white blocks along the top, and a white square flashes for the first six
//! frames of each second. The tracks are a 440 Hz tone, a 1000 Hz tone, and a
//! beep that begins with each flash.
#![allow(dead_code)]
use cv_player::Picture;
use std::{path::{Path, PathBuf}, process::Command, sync::Mutex};

pub const FPS: f64 = 60.0;

#[derive(Clone, Copy)]
pub struct Clip { pub name: &'static str, pub size: [u32; 2], pub seconds: u32, pub gop: u32, pub codec: &'static [&'static str], pub sound: Sound, pub drop: &'static str }
#[derive(Clone, Copy, PartialEq)]
pub enum Sound { Three, None, /** One track that stops after three seconds. */ Short }

pub const X264: &[&str] = &["-c:v", "libx264", "-preset", "veryfast"];
pub const X265: &[&str] = &["-c:v", "libx265", "-preset", "ultrafast", "-tag:v", "hvc1", "-x265-params", "log-level=error"];
pub const AV1: &[&str] = &["-c:v", "libsvtav1", "-preset", "10", "-svtav1-params", "progress=0"];
pub const HDR: &[&str] = &["-c:v", "libx265", "-preset", "ultrafast", "-tag:v", "hvc1", "-pix_fmt", "yuv420p10le",
    "-x265-params", "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc"];

pub const SMALL: Clip = Clip { name: "small.mp4", size: [640, 360], seconds: 8, gop: 120, codec: X264, sound: Sound::Three, drop: "" };
/// What a recorder makes when the game's own frame rate wanders.
pub const UNEVEN: Clip = Clip { name: "wandering.mkv", drop: "select='not(mod(n,7))+between(mod(n,120),30,50)+eq(mod(n,120),53)'", ..SMALL };

static MAKING: Mutex<()> = Mutex::new(());

impl Clip {
    /// The file, made on first use and kept with the build. `folder` overrides where.
    pub fn file(&self) -> PathBuf {
        let folder = std::env::var_os("CLIPVAULT_TEST_CLIPS").map_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).join("clips"), PathBuf::from);
        let path = folder.join(self.name);
        let _one = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if path.exists() { return path }
        std::fs::create_dir_all(&folder).unwrap();
        let (part, d) = (folder.join(format!("part-{}-{}", std::process::id(), self.name)), self.seconds);
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &self.picture()]);
        for sound in ["sine=440:r=48000,volume=2".to_owned(), "sine=1000:r=48000,volume=2".to_owned(), "aevalsrc='0.25*sin(2*PI*2500*t)*lt(mod(t,1),0.1)':s=48000".to_owned()] {
            c.args(["-f", "lavfi", "-t", &if self.sound == Sound::Short { 3 } else { d }.to_string(), "-i", &sound]);
        }
        c.args(["-map", "0:v"]);
        match self.sound { Sound::Three => { c.args(["-map", "1:a", "-map", "2:a", "-map", "3:a"]); } Sound::Short => { c.args(["-map", "1:a"]); } Sound::None => {} }
        c.args(self.codec).args(["-g", &self.gop.to_string(), "-fps_mode", "vfr", "-c:a", "aac", "-b:a", "160k", "-ac", "2"]).arg(&part);
        assert!(c.status().expect("these tests need ffmpeg on the PATH").success(), "ffmpeg could not make {}", self.name);
        std::fs::rename(part, &path).unwrap();
        path
    }

    fn picture(&self) -> String {
        let [w, h] = self.size;
        let b = w / 16;
        let mut f = format!("testsrc2=s={w}x{h}:r={FPS}:d={},format=yuv420p,drawbox=x=0:y=0:w=iw:h={b}:color=black:t=fill", self.seconds);
        for i in 0..14 { f += &format!(",drawbox=x={}:y=0:w={b}:h={b}:color=white:t=fill:enable='mod(floor(n/{}),2)'", b + i * b, 1 << i) }
        let square = format!("x={}:y={}:w={}:h={}", w / 2 - b, h / 2, b * 2, b * 2);
        f += &format!(",drawbox={square}:color=black:t=fill,drawbox={square}:color=white:t=fill:enable='lt(mod(n,60),6)'");
        if !self.drop.is_empty() { f += &format!(",{}", self.drop) }
        f
    }
}

/// The frame number drawn into the picture.
pub fn number(p: &Picture) -> i64 {
    // The blocks are a sixteenth of the width, and pictures here are 16 by 9.
    (0..14).map(|i| ((p.brightness((1.5 + i as f32) / 16.0, 0.05) > 0.4) as i64) << i).sum()
}
pub fn flashes(p: &Picture) -> bool { p.brightness(0.5, 0.56) > 0.4 }

/// Strength of one tone in the left of some stereo sound.
pub fn tone(mix: &[f32], rate: f64, hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    let n = mix.len() / 2;
    for i in 0..n {
        let a = 2.0 * std::f64::consts::PI * hz * i as f64 / rate;
        re += mix[i * 2] as f64 * a.cos();
        im += mix[i * 2] as f64 * a.sin();
    }
    2.0 * (re * re + im * im).sqrt() / n.max(1) as f64
}
