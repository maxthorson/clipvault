//! Small owning wrappers over the FFmpeg C API.
use ffmpeg_sys_next::*;
use std::{ffi::{CStr, CString, c_int, c_void}, path::Path, ptr, sync::{Arc, atomic::{AtomicBool, Ordering::*}}};

pub type Res<T> = Result<T, String>;

pub fn check(code: c_int) -> Res<c_int> {
    if code >= 0 { return Ok(code) }
    let mut text = [0 as std::ffi::c_char; 256];
    unsafe {
        av_strerror(code, text.as_mut_ptr(), text.len());
        Err(CStr::from_ptr(text.as_ptr()).to_string_lossy().into_owned())
    }
}

const AGAIN: c_int = AVERROR(EAGAIN);
/// Not an error: the decoder wants more input, or has given everything.
pub fn is_waiting(code: c_int) -> bool { code == AGAIN || code == AVERROR_EOF }

pub fn seconds(ts: i64, base: AVRational) -> f64 { ts as f64 * base.num as f64 / base.den as f64 }
/// Like [`seconds`], for a stamp that may be missing.
pub fn stamp(ts: i64, base: AVRational) -> Option<f64> { (ts != AV_NOPTS_VALUE).then(|| seconds(ts, base)) }

pub struct Frame(*mut AVFrame);
unsafe impl Send for Frame {}
// Nobody writes to a frame once it is shared: `Decoder::receive` takes `&mut`.
unsafe impl Sync for Frame {}
impl Frame {
    pub fn new() -> Self {
        let raw = unsafe { av_frame_alloc() };
        assert!(!raw.is_null(), "out of memory");
        Frame(raw)
    }
    pub fn raw(&self) -> &AVFrame { unsafe { &*self.0 } }
    pub fn time(&self, base: AVRational) -> Option<f64> { stamp(self.raw().best_effort_timestamp, base) }
    pub fn on_gpu(&self) -> bool { self.raw().format == GPU.1 as c_int }

    /// The picture in ordinary memory, as NV12 or P010 if it was on the
    /// graphics card. Others are shared, not copied.
    pub fn download(&self) -> Res<Frame> {
        let out = Frame::new();
        unsafe {
            check(if self.on_gpu() { av_hwframe_transfer_data(out.0, self.0, 0) } else { av_frame_ref(out.0, self.0) })?;
            check(av_frame_copy_props(out.0, self.0))?;
        }
        Ok(out)
    }

    /// One row after another of plane `index`, and the bytes from one row to
    /// the next. The rows are `bytes` long.
    pub fn plane(&self, index: usize, bytes: usize, rows: usize) -> Option<(&[u8], usize)> {
        let (data, stride) = (*self.raw().data.get(index)?, usize::try_from(self.raw().linesize[index]).ok()?);
        if data.is_null() || rows == 0 || stride < bytes { return None }
        Some((unsafe { std::slice::from_raw_parts(data, stride * (rows - 1) + bytes) }, stride))
    }
    pub fn layout(&self) -> Option<&'static AVPixFmtDescriptor> {
        let format = self.raw().format;
        if format < 0 { return None }
        // FFmpeg set the number, so it is one of the enum's.
        unsafe { av_pix_fmt_desc_get(std::mem::transmute::<c_int, AVPixelFormat>(format)).as_ref() }
    }
    /// Whether the window can draw it: separate planes of 8 to 16 bits. That is
    /// every format the decoders for recorded video hand out.
    pub fn is_drawable(&self) -> bool {
        let Some(l) = self.layout() else { return false };
        let odd = AV_PIX_FMT_FLAG_BE | AV_PIX_FMT_FLAG_PAL | AV_PIX_FMT_FLAG_BITSTREAM | AV_PIX_FMT_FLAG_HWACCEL | AV_PIX_FMT_FLAG_BAYER | AV_PIX_FMT_FLAG_FLOAT;
        let comps = &l.comp[..l.nb_components.min(3) as usize];
        self.raw().width > 0 && self.raw().height > 0 && l.flags & odd as u64 == 0
            && (l.flags & AV_PIX_FMT_FLAG_PLANAR as u64 != 0 || l.nb_components == 1)
            && comps.iter().all(|c| (8..=16).contains(&c.depth) && matches!(c.step, 1 | 2 | 4) && c.offset + (c.depth > 8) as i32 <= 3)
    }
    pub fn bytes(&self) -> usize {
        self.raw().buf.iter().filter_map(|b| unsafe { b.as_ref() }).map(|b| b.size).sum()
    }
}
impl Drop for Frame { fn drop(&mut self) { unsafe { av_frame_free(&mut self.0) } } }

pub struct Packet(*mut AVPacket);
unsafe impl Send for Packet {}
impl Packet {
    pub fn new() -> Self {
        let raw = unsafe { av_packet_alloc() };
        assert!(!raw.is_null(), "out of memory");
        Packet(raw)
    }
    pub fn raw(&self) -> &AVPacket { unsafe { &*self.0 } }
}
impl Drop for Packet { fn drop(&mut self) { unsafe { av_packet_free(&mut self.0) } } }

pub enum Read { Packet, End, /** The drive is gone, or the file is. */ Broken(String) }

pub struct Input { raw: *mut AVFormatContext, _quit: Arc<AtomicBool> }
unsafe impl Send for Input {}

/// A slow or sleeping drive can hold a read for seconds. A closed clip must not wait for it.
unsafe extern "C" fn interrupted(quit: *mut c_void) -> c_int { unsafe { (*(quit as *const AtomicBool)).load(Relaxed) as c_int } }

impl Input {
    pub fn open(path: &Path, quit: &Arc<AtomicBool>) -> Res<Self> {
        let name = CString::new(path.to_str().ok_or("The path has characters that can't be read")?).map_err(|e| e.to_string())?;
        unsafe {
            let mut raw = avformat_alloc_context();
            assert!(!raw.is_null(), "out of memory");
            (*raw).interrupt_callback = AVIOInterruptCB { callback: Some(interrupted), opaque: Arc::as_ptr(quit) as *mut c_void };
            // On failure this frees the context.
            check(avformat_open_input(&mut raw, name.as_ptr(), ptr::null(), ptr::null_mut()))?;
            let input = Input { raw, _quit: quit.clone() };
            check(avformat_find_stream_info(raw, ptr::null_mut()))?;
            Ok(input)
        }
    }
    pub fn streams(&self) -> &[*mut AVStream] {
        unsafe {
            let count = (*self.raw).nb_streams as usize;
            if count == 0 { &[] } else { std::slice::from_raw_parts((*self.raw).streams, count) }
        }
    }
    pub fn stream(&self, index: usize) -> &AVStream { unsafe { &*self.streams()[index] } }
    pub fn codec(&self, index: usize) -> &AVCodecParameters { unsafe { &*self.stream(index).codecpar } }
    /// The streams of one kind, without cover pictures.
    pub fn of(&self, kind: AVMediaType) -> Vec<usize> {
        (0..self.streams().len()).filter(|&i| self.codec(i).codec_type == kind && self.stream(i).disposition & AV_DISPOSITION_ATTACHED_PIC == 0).collect()
    }
    /// The others are not handed out. In MP4 they are not even read.
    pub fn keep_only(&mut self, wanted: &[usize]) {
        for (i, s) in self.streams().iter().enumerate() {
            unsafe { (**s).discard = if wanted.contains(&i) { AVDiscard::AVDISCARD_DEFAULT } else { AVDiscard::AVDISCARD_ALL } }
        }
    }
    pub fn duration(&self) -> f64 { stamp(unsafe { (*self.raw).duration }, AV_TIME_BASE_Q).unwrap_or(0.0).max(0.0) }
    pub fn start(&self) -> f64 { stamp(unsafe { (*self.raw).start_time }, AV_TIME_BASE_Q).unwrap_or(0.0) }

    pub fn read(&mut self, packet: &mut Packet) -> Read {
        unsafe {
            av_packet_unref(packet.0);
            let code = av_read_frame(self.raw, packet.0);
            if code >= 0 { return Read::Packet }
            // A half-written file ends early. That is not a broken drive.
            let drive = (*self.raw).pb.as_ref().map_or(0, |pb| pb.error);
            let cause = if code == AVERROR_EOF || code == AVERROR_INVALIDDATA { drive } else { code };
            if cause >= 0 || cause == AVERROR_EOF || cause == AVERROR_INVALIDDATA { Read::End } else { Read::Broken(check(cause).unwrap_err()) }
        }
    }
    pub fn seek_before(&mut self, stream: usize, at: f64) -> Res<()> {
        let base = self.stream(stream).time_base;
        let ts = (at * base.den as f64 / base.num as f64) as i64;
        check(unsafe { av_seek_frame(self.raw, stream as c_int, ts, AVSEEK_FLAG_BACKWARD) }).map(|_| ())
    }
    /// The last key frame at or before `at`, if the file has an index that says so.
    pub fn key_before(&self, stream: usize, at: f64) -> Option<f64> {
        let s = self.streams()[stream];
        let base = self.stream(stream).time_base;
        let ts = (at * base.den as f64 / base.num as f64).round() as i64;
        let entry = unsafe { avformat_index_get_entry_from_timestamp(s, ts, AVSEEK_FLAG_BACKWARD).as_ref()? };
        Some(seconds(entry.timestamp, base))
    }
    /// Quarter turns to the right that a phone's recording asks for.
    pub fn turns(&self, stream: usize) -> u32 {
        let par = self.codec(stream);
        unsafe {
            let side = av_packet_side_data_get(par.coded_side_data, par.nb_coded_side_data, AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX);
            let Some(side) = side.as_ref() else { return 0 };
            if side.size < 36 { return 0 }
            let left = av_display_rotation_get(side.data as *const i32);
            if left.is_finite() { (-left / 90.0).round().rem_euclid(4.0) as u32 } else { 0 }
        }
    }
}
impl Drop for Input { fn drop(&mut self) { unsafe { avformat_close_input(&mut self.raw) } } }

pub struct Decoder { raw: *mut AVCodecContext, pub hardware: bool, pub name: String }
unsafe impl Send for Decoder {}
impl Drop for Decoder { fn drop(&mut self) { unsafe { avcodec_free_context(&mut self.raw) } } }

#[cfg(target_os = "macos")]
const GPU: (AVHWDeviceType, AVPixelFormat) = (AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX, AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX);
#[cfg(not(target_os = "macos"))]
const GPU: (AVHWDeviceType, AVPixelFormat) = (AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA, AVPixelFormat::AV_PIX_FMT_D3D11);

/// Take the graphics card's format when offered. FFmpeg asks again without it
/// if the card refuses this stream. `opaque` set means pretend it does.
unsafe extern "C" fn choose(context: *mut AVCodecContext, offered: *const AVPixelFormat) -> AVPixelFormat {
    unsafe {
        let refuse = !(*context).opaque.is_null();
        let formats = || (0..).map(|i| *offered.add(i)).take_while(|f| *f != AVPixelFormat::AV_PIX_FMT_NONE);
        formats().find(|f| *f == GPU.1 && !refuse)
            .or_else(|| formats().find(|f| (*av_pix_fmt_desc_get(*f)).flags & AV_PIX_FMT_FLAG_HWACCEL as u64 == 0))
            .unwrap_or(AVPixelFormat::AV_PIX_FMT_NONE)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Help { Card, /** For tests: the card is there and refuses the stream. */ Refusing, Off }

impl Decoder {
    pub fn open(input: &Input, stream: usize, help: Help) -> Res<Self> {
        unsafe {
            let par = input.stream(stream).codecpar;
            let id = (*par).codec_id;
            let video = (*par).codec_type == AVMediaType::AVMEDIA_TYPE_VIDEO;
            let card = video && help != Help::Off;
            // FFmpeg's own AV1 decoder only drives a card. dav1d is the software one and is found first.
            let codec = if card && id == AVCodecID::AV_CODEC_ID_AV1 { avcodec_find_decoder_by_name(c"av1".as_ptr()) } else { avcodec_find_decoder(id) };
            if codec.is_null() {
                return Err(format!("There is no decoder for {}", CStr::from_ptr(avcodec_get_name(id)).to_string_lossy()));
            }
            let raw = avcodec_alloc_context3(codec);
            assert!(!raw.is_null(), "out of memory");
            let me = Decoder { raw, hardware: card, name: CStr::from_ptr((*codec).name).to_string_lossy().into() };
            check(avcodec_parameters_to_context(raw, par))?;
            (*raw).pkt_timebase = input.stream(stream).time_base;
            if card {
                check(av_hwdevice_ctx_create(&mut (*raw).hw_device_ctx, GPU.0, ptr::null(), ptr::null_mut(), 0))?;
                (*raw).get_format = Some(choose);
                (*raw).extra_hw_frames = 4; // The reader holds on to this frame and the one before it.
                (*raw).thread_count = 1;
                if help == Help::Refusing { (*raw).opaque = ptr::NonNull::dangling().as_ptr() }
            } else if video {
                (*raw).thread_count = 0;
            }
            check(avcodec_open2(raw, codec, ptr::null_mut()))?;
            Ok(me)
        }
    }
    pub fn send(&mut self, packet: Option<&Packet>) -> c_int { unsafe { avcodec_send_packet(self.raw, packet.map_or(ptr::null(), |p| p.0)) } }
    pub fn receive(&mut self, frame: &mut Frame) -> c_int { unsafe { avcodec_receive_frame(self.raw, frame.0) } }
    pub fn flush(&mut self) { unsafe { avcodec_flush_buffers(self.raw) } }
    pub fn skip_unreferenced(&mut self, on: bool) {
        unsafe { (*self.raw).skip_frame = if on { AVDiscard::AVDISCARD_NONREF } else { AVDiscard::AVDISCARD_DEFAULT } }
    }
}

/// Turns any sound into stereo `f32` at the output's rate. It notices when the
/// sound changes its own rate or channels on the way.
pub struct Resampler { raw: *mut SwrContext, rate: c_int, from: (c_int, c_int, c_int) }
unsafe impl Send for Resampler {}
impl Resampler {
    pub fn new(rate: u32) -> Self { Resampler { raw: ptr::null_mut(), rate: rate as c_int, from: (0, 0, 0) } }
    pub fn reset(&mut self) { self.from = (0, 0, 0) }
    /// Replaces `out` with what comes from `frame`.
    pub fn run(&mut self, frame: &Frame, out: &mut Vec<f32>) -> Res<()> {
        out.clear();
        let f = frame.raw();
        let from = (f.format, f.sample_rate, f.ch_layout.nb_channels);
        unsafe {
            if self.from != from {
                let mut stereo: AVChannelLayout = std::mem::zeroed();
                av_channel_layout_default(&mut stereo, 2);
                swr_free(&mut self.raw);
                check(swr_alloc_set_opts2(&mut self.raw, &stereo, AVSampleFormat::AV_SAMPLE_FMT_FLT, self.rate, &f.ch_layout,
                                          std::mem::transmute::<c_int, AVSampleFormat>(f.format), f.sample_rate, 0, ptr::null_mut()))?;
                check(swr_init(self.raw))?;
                self.from = from;
            }
            let room = check(swr_get_out_samples(self.raw, f.nb_samples))?;
            out.resize(room as usize * 2, 0.0);
            let mut to = [out.as_mut_ptr() as *mut u8];
            let n = check(swr_convert(self.raw, to.as_mut_ptr(), room, f.extended_data as *mut *const u8, f.nb_samples))?;
            out.truncate(n as usize * 2);
        }
        Ok(())
    }
}
impl Drop for Resampler { fn drop(&mut self) { unsafe { swr_free(&mut self.raw) } } }

/// FFmpeg writes warnings about damaged files to the terminal by itself.
pub fn quiet() { unsafe { av_log_set_level(AV_LOG_FATAL) } }
