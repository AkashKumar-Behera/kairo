//! The laptop's live screen for a remote page: capture the primary display (GDI, scaled down, mouse pointer drawn
//! in), encode H.264 (OpenH264, screen-content mode) and send it over a WebRTC track. Also turns the page's taps
//! and keys into real mouse and keyboard input.

use rtc::interceptor::Registry;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_H264, MediaEngine};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use serde_json::Value;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::peer_connection::{PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCIceGatheringState, RTCPeerConnectionState};

/// Frames per second sent to the viewer.
const FPS: u32 = 30;
/// The picture is scaled down to at most this width (sharp text, modest CPU and bandwidth).
const MAX_WIDTH: i32 = 1600;
const BITRATE: u32 = 5_000_000;

/// The screens that can be shared: [left, top, right, bottom], main screen first (Windows: every monitor,
/// virtual displays included; macOS: the main display only for now).
pub fn displays() -> Vec<[i32; 4]> {
    #[cfg(windows)]
    {
        kairo_mcp_laptop::show::monitors()
    }
    #[cfg(not(windows))]
    {
        vec![[0, 0, 0, 0]]
    }
}

/// The screen shown first: the one Kairo works on (e.g. a virtual display), else the main one.
pub fn default_display() -> usize {
    #[cfg(windows)]
    {
        let all = displays();
        kairo_mcp_laptop::show::work_monitor().and_then(|w| all.iter().position(|m| *m == w)).unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// The screen being shared now; taps and clicks land on it.
static SHARED: std::sync::Mutex<Option<[i32; 4]>> = std::sync::Mutex::new(None);

pub fn available() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

struct Handler {
    gathered: tokio::sync::mpsc::Sender<()>,
    running: Arc<AtomicBool>,
    connected: tokio::sync::mpsc::Sender<()>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.gathered.try_send(());
        }
    }
    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        match state {
            RTCPeerConnectionState::Connected => {
                let _ = self.connected.try_send(());
            }
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Disconnected | RTCPeerConnectionState::Closed => {
                self.running.store(false, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

/// One viewer's screen stream.
pub struct Stream {
    pc: Box<dyn PeerConnection>,
    running: Arc<AtomicBool>,
}

impl Stream {
    /// Answers the page's WebRTC offer; the screen starts flowing once the connection is up.
    /// `ip` is the address the page reached us on (Tailscale or 127.0.0.1): media uses only that address.
    pub async fn answer(offer: Value, ip: IpAddr, display: usize, notes: tokio::sync::mpsc::Sender<String>) -> Result<(Stream, Value), String> {
        if !available() {
            return Err("screen sharing works on Windows and macOS only".into());
        }
        let offer: RTCSessionDescription = serde_json::from_value(offer).map_err(|e| format!("bad offer: {e}"))?;
        let codec = RTCRtpCodecParameters {
            rtp_codec: RTCRtpCodec {
                mime_type: MIME_TYPE_H264.to_owned(),
                clock_rate: 90000,
                channels: 0,
                sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".to_owned(),
                rtcp_feedback: vec![],
            },
            payload_type: 102,
            ..Default::default()
        };
        let mut media = MediaEngine::default();
        media.register_codec(codec.clone(), RtpCodecKind::Video).map_err(|e| e.to_string())?;
        let registry = register_default_interceptors(Registry::new(), &mut media).map_err(|e| e.to_string())?;
        let running = Arc::new(AtomicBool::new(true));
        let (gathered_tx, mut gathered_rx) = tokio::sync::mpsc::channel(1);
        let (connected_tx, mut connected_rx) = tokio::sync::mpsc::channel(1);
        let handler = Arc::new(Handler { gathered: gathered_tx, running: running.clone(), connected: connected_tx });
        let runtime = webrtc::runtime::default_runtime().ok_or("no async runtime")?;
        let pc = PeerConnectionBuilder::new()
            .with_configuration(RTCConfigurationBuilder::new().build())
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            .with_runtime(runtime)
            .with_udp_addrs(vec![format!("{ip}:0")])
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let ssrc: u32 = {
            let mut b = [0u8; 4];
            getrandom::fill(&mut b).map_err(|e| e.to_string())?;
            u32::from_le_bytes(b)
        };
        let track = Arc::new(
            TrackLocalStaticSample::new(
                Instant::now(),
                MediaStreamTrack::new(
                    "kairo-screen".into(),
                    "kairo-screen-video".into(),
                    "Kairo screen".into(),
                    RtpCodecKind::Video,
                    vec![RTCRtpEncodingParameters {
                        rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                        codec: codec.rtp_codec.clone(),
                        ..Default::default()
                    }],
                ),
            )
            .map_err(|e| e.to_string())?,
        );
        let sender = pc.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await.map_err(|e| e.to_string())?;
        pc.set_remote_description(offer).await.map_err(|e| e.to_string())?;
        let answer = pc.create_answer(None).await.map_err(|e| e.to_string())?;
        pc.set_local_description(answer).await.map_err(|e| e.to_string())?;
        let _ = tokio::time::timeout(Duration::from_secs(3), gathered_rx.recv()).await;
        let local = pc.local_description().await.ok_or("no answer")?;
        let answer = serde_json::to_value(&local).map_err(|e| e.to_string())?;

        let run = running.clone();
        tokio::spawn(async move {
            if tokio::time::timeout(Duration::from_secs(20), connected_rx.recv()).await.is_err() {
                run.store(false, Ordering::Relaxed);
                return;
            }
            let pt = match sender.get_parameters().await {
                Ok(p) => p.rtp_parameters.codecs.first().map(|c| c.payload_type).unwrap_or(102),
                Err(_) => 102,
            };
            // frames are captured and encoded on a plain thread; the async side only sends them
            let (ftx, mut frx) = tokio::sync::mpsc::channel::<bytes::Bytes>(2);
            let run2 = run.clone();
            std::thread::spawn(move || capture_loop(ftx, run2, display, notes));
            while let Some(frame) = frx.recv().await {
                if !run.load(Ordering::Relaxed) {
                    break;
                }
                let s = Sample { data: frame, duration: Duration::from_millis(1000 / FPS as u64), ..Sample::new(Instant::now()) };
                if track.sample_writer(ssrc, pt).write_sample(&s).await.is_err() {
                    break;
                }
            }
            run.store(false, Ordering::Relaxed);
        });
        Ok((Stream { pc: Box::new(pc), running }, answer))
    }

    pub async fn stop(self) {
        self.running.store(false, Ordering::Relaxed);
        let _ = self.pc.close().await;
    }
}

/// Captures, encodes and hands over frames until `running` goes false or the viewer is gone. Capture (with the
/// colour conversion) and encoding run on two threads at once, so the frame rate is set by the slower one.
#[cfg(any(windows, target_os = "macos"))]
fn capture_loop(out: tokio::sync::mpsc::Sender<bytes::Bytes>, running: Arc<AtomicBool>, display: usize, notes: tokio::sync::mpsc::Sender<String>) {
    let say = move |text: String| {
        let _ = notes.try_send(serde_json::json!({ "t": "error", "text": text }).to_string());
    };
    use openh264::encoder::{BitRate, Complexity, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType};
    use openh264::formats::YUVBuffer;
    // KAIRO_REMOTE_STATS=1 prints frames per second and where the time goes, every 5 s
    let stats = std::env::var_os("KAIRO_REMOTE_STATS").is_some();
    let (ytx, yrx) = std::sync::mpsc::sync_channel::<YUVBuffer>(1);
    let run_cap = running.clone();
    let capturer = std::thread::spawn(move || {
        #[cfg(windows)]
        let mut cap = {
            let rect = displays().get(display).copied().or_else(|| displays().first().copied());
            *SHARED.lock().unwrap() = rect;
            let Some(rect) = rect else { return };
            match win::Capture::new(rect) {
                Ok(c) => c,
                Err(e) => {
                    say(format!("screen capture failed: {e}"));
                    return;
                }
            }
        };
        #[cfg(target_os = "macos")]
        let mut cap = {
            let _ = display;
            match mac::Capture::new() {
                Ok(c) => c,
                Err(e) => {
                    say(format!("Screen capture is not allowed: {e}. Then quit Kairo (Cmd+Q), open it again and reload this page."));
                    return;
                }
            }
        };
        let period = Duration::from_millis(1000 / FPS as u64);
        let (mut n, mut spent, mut since) = (0u32, Duration::ZERO, Instant::now());
        let mut got_any = false;
        while run_cap.load(Ordering::Relaxed) {
            let t0 = Instant::now();
            let Some(frame) = cap.grab() else {
                if !got_any {
                    say(if cfg!(target_os = "macos") {
                        "No picture from the screen. On the Mac: System Settings → Privacy & Security → Screen & System Audio Recording → switch Kairo on, quit Kairo (Cmd+Q), open it again and reload this page.".into()
                    } else {
                        "No picture from the screen.".into()
                    });
                }
                break;
            };
            got_any = true;
            let mut yuv = YUVBuffer::new(frame.width, frame.height);
            if frame.bgra {
                yuv.read_rgb8(openh264::formats::BgraSliceU8::new(frame.data, (frame.width, frame.height)));
            } else {
                yuv.read_rgb8(openh264::formats::RgbaSliceU8::new(frame.data, (frame.width, frame.height)));
            }
            // the encoder takes the newest picture; if it is still busy this one is skipped
            match ytx.try_send(yuv) {
                Ok(()) | Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                Err(_) => break,
            }
            if stats {
                n += 1;
                spent += t0.elapsed();
                if since.elapsed() >= Duration::from_secs(5) {
                    eprintln!("[kairo-remote] capture+convert {:.1} ms ({:.1}/s)", spent.as_secs_f64() * 1000.0 / n as f64, n as f64 / since.elapsed().as_secs_f64());
                    (n, spent, since) = (0, Duration::ZERO, Instant::now());
                }
            }
            if let Some(rest) = period.checked_sub(t0.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    });
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .complexity(Complexity::Low)
        .bitrate(BitRate::from_bps(BITRATE))
        .max_frame_rate(FrameRate::from_hz(FPS as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .intra_frame_period(IntraFramePeriod::from_num_frames(FPS * 2))
        .num_threads(2);
    let Ok(mut enc) = Encoder::with_api_config(openh264::OpenH264API::from_source(), config) else {
        running.store(false, Ordering::Relaxed);
        return;
    };
    let (mut size, mut n, mut spent, mut since) = ((0, 0), 0u32, Duration::ZERO, Instant::now());
    while running.load(Ordering::Relaxed) {
        let Ok(yuv) = yrx.recv_timeout(Duration::from_secs(3)) else { break };
        let t0 = Instant::now();
        use openh264::formats::YUVSource;
        if yuv.dimensions() != size {
            // a new screen size starts with a full picture
            size = yuv.dimensions();
            enc.force_intra_frame();
        }
        if let Ok(bits) = enc.encode(&yuv) {
            let v = bits.to_vec();
            if !v.is_empty() {
                // drop a frame rather than queue it when the network is behind (keeps lag low)
                match out.try_send(bytes::Bytes::from(v)) {
                    Ok(()) | Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {}
                    Err(_) => break,
                }
            }
        }
        if stats {
            n += 1;
            spent += t0.elapsed();
            if since.elapsed() >= Duration::from_secs(5) {
                eprintln!("[kairo-remote] encode {:.1} ms, {:.1} fps sent", spent.as_secs_f64() * 1000.0 / n as f64, n as f64 / since.elapsed().as_secs_f64());
                (n, spent, since) = (0, Duration::ZERO, Instant::now());
            }
        }
    }
    running.store(false, Ordering::Relaxed);
    let _ = capturer.join();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn capture_loop(_out: tokio::sync::mpsc::Sender<bytes::Bytes>, _running: Arc<AtomicBool>, _display: usize, _notes: tokio::sync::mpsc::Sender<String>) {}

/// One captured picture: tightly packed 4-byte pixels, even width and height.
#[allow(dead_code)]
struct Frame<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
    /// BGRA (Windows GDI) or RGBA (macOS).
    bgra: bool,
}

/// A tap, scroll or key from the page. Positions are 0..1 across the shared (primary) screen.
pub fn input(v: &Value) -> Result<(), String> {
    #[cfg(windows)]
    {
        use kairo_mcp_laptop::input;
        let [l, t, r, b] = SHARED.lock().unwrap().or_else(|| displays().first().copied()).ok_or("no screen")?;
        let (sw, sh) = (r - l, b - t);
        let at = |v: &Value| -> (i32, i32) {
            let x = v["x"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0);
            let y = v["y"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0);
            (l + (x * (sw - 1) as f64).round() as i32, t + (y * (sh - 1) as f64).round() as i32)
        };
        match v["t"].as_str().unwrap_or("") {
            "click" => {
                let (x, y) = at(v);
                input::click(x, y, v["button"].as_str().unwrap_or("left"), v["double"].as_bool().unwrap_or(false))
            }
            "move" => {
                let (x, y) = at(v);
                input::move_to(x, y)
            }
            "scroll" => input::scroll(v["notches"].as_i64().unwrap_or(0).clamp(-20, 20) as i32, false),
            "key" => input::press(v["keys"].as_str().unwrap_or("")),
            "drag" => input::drag(at(&v["from"]), at(&v["to"])),
            "type" => {
                let t = v["text"].as_str().unwrap_or("");
                if t.chars().count() > 2000 { Err("too much text at once".into()) } else { input::type_text(t) }
            }
            _ => Ok(()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        mac::input(v)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = v;
        Err("remote control works on Windows and macOS only".into())
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Captures the primary screen, scaled to at most `MAX_WIDTH` wide (even sizes, as H.264 needs).
    pub struct Capture {
        screen: HDC,
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        src: [i32; 4],
        pub width: i32,
        pub height: i32,
    }

    unsafe impl Send for Capture {}

    impl Capture {
        pub fn new(src: [i32; 4]) -> Result<Capture, String> {
            unsafe {
                let (sw, sh) = (src[2] - src[0], src[3] - src[1]);
                if sw <= 0 || sh <= 0 {
                    return Err("no screen".into());
                }
                let scale = (super::MAX_WIDTH as f64 / sw as f64).min(1.0);
                let width = ((sw as f64 * scale) as i32) & !1;
                let height = ((sh as f64 * scale) as i32) & !1;
                let screen = GetDC(std::ptr::null_mut());
                let mem = CreateCompatibleDC(screen);
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = width;
                info.bmiHeader.biHeight = -height; // top-down rows
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;
                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(mem, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                if bmp.is_null() || bits.is_null() {
                    DeleteDC(mem);
                    ReleaseDC(std::ptr::null_mut(), screen);
                    return Err("could not make the capture bitmap".into());
                }
                let old = SelectObject(mem, bmp);
                SetStretchBltMode(mem, COLORONCOLOR);
                SetBrushOrgEx(mem, 0, 0, std::ptr::null_mut());
                Ok(Capture { screen, mem, bmp, old, bits: bits as *mut u8, src, width, height })
            }
        }

        /// One frame as BGRA bytes, mouse pointer included.
        pub fn grab(&mut self) -> Option<super::Frame<'_>> {
            unsafe {
                let ok = StretchBlt(self.mem, 0, 0, self.width, self.height, self.screen, self.src[0], self.src[1], self.src[2] - self.src[0], self.src[3] - self.src[1], SRCCOPY | CAPTUREBLT);
                if ok == 0 {
                    return None;
                }
                let mut ci: CURSORINFO = std::mem::zeroed();
                ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
                if GetCursorInfo(&mut ci) != 0 && ci.flags & CURSOR_SHOWING != 0 {
                    let mut ii: ICONINFO = std::mem::zeroed();
                    if GetIconInfo(ci.hCursor, &mut ii) != 0 {
                        let sx = self.width as f64 / (self.src[2] - self.src[0]) as f64;
                        let sy = self.height as f64 / (self.src[3] - self.src[1]) as f64;
                        let x = ((ci.ptScreenPos.x - self.src[0] - ii.xHotspot as i32) as f64 * sx) as i32;
                        let y = ((ci.ptScreenPos.y - self.src[1] - ii.yHotspot as i32) as f64 * sy) as i32;
                        DrawIconEx(self.mem, x, y, ci.hCursor, 0, 0, 0, std::ptr::null_mut(), DI_NORMAL);
                        if !ii.hbmMask.is_null() {
                            DeleteObject(ii.hbmMask);
                        }
                        if !ii.hbmColor.is_null() {
                            DeleteObject(ii.hbmColor);
                        }
                    }
                }
                GdiFlush();
                Some(super::Frame {
                    data: std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize),
                    width: self.width as usize,
                    height: self.height as usize,
                    bgra: true,
                })
            }
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem, self.old);
                DeleteObject(self.bmp);
                DeleteDC(self.mem);
                ReleaseDC(std::ptr::null_mut(), self.screen);
            }
        }
    }
}

/// macOS: ScreenCaptureKit through xcap (pointer drawn in, Retina delivered at the logical size) and input through
/// enigo. The first use asks for Screen Recording and Accessibility in System Settings → Privacy & Security.
#[cfg(target_os = "macos")]
mod mac {
    use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
    use serde_json::Value;
    use std::sync::Mutex;

    pub struct Capture {
        _rec: xcap::VideoRecorder,
        rx: xcap::FrameReceiver,
        buf: Vec<u8>,
    }

    impl Capture {
        pub fn new() -> Result<Capture, String> {
            let monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
            let m = monitors.iter().find(|m| m.is_primary().unwrap_or(false)).or(monitors.first()).ok_or("no display")?;
            let opts = xcap::VideoRecorderOptions::default()
                .fps(super::FPS)
                .captures_cursor(true)
                .output_size(xcap::OutputSize::Logical);
            let (rec, rx) = m.video_recorder_with_options(opts).map_err(|e| e.to_string())?;
            rec.start().map_err(|e| format!("{e} (allow Screen Recording for Kairo in System Settings → Privacy & Security)"))?;
            Ok(Capture { _rec: rec, rx, buf: Vec::new() })
        }

        /// The newest frame, scaled down by whole steps to at most MAX_WIDTH and cropped to even sizes.
        pub fn grab(&mut self) -> Option<super::Frame<'_>> {
            let f = self.rx.recv_timeout(std::time::Duration::from_secs(2)).ok()?;
            let (sw, sh) = (f.width as usize, f.height as usize);
            if sw == 0 || sh == 0 || f.raw.len() < sw * sh * 4 {
                return None;
            }
            let step = sw.div_ceil(super::MAX_WIDTH as usize).max(1);
            let (w, h) = ((sw / step) & !1, (sh / step) & !1);
            self.buf.resize(w * h * 4, 0);
            for y in 0..h {
                let src_row = &f.raw[(y * step) * sw * 4..];
                let dst = &mut self.buf[y * w * 4..(y + 1) * w * 4];
                if step == 1 {
                    dst.copy_from_slice(&src_row[..w * 4]);
                } else {
                    for x in 0..w {
                        dst[x * 4..x * 4 + 4].copy_from_slice(&src_row[x * step * 4..x * step * 4 + 4]);
                    }
                }
            }
            Some(super::Frame { data: &self.buf, width: w, height: h, bgra: false })
        }
    }

    static ENIGO: Mutex<Option<Enigo>> = Mutex::new(None);

    fn key_of(name: &str) -> Option<Key> {
        Some(match name {
            "enter" | "return" => Key::Return,
            "tab" => Key::Tab,
            "esc" | "escape" => Key::Escape,
            "space" => Key::Space,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "up" => Key::UpArrow,
            "down" => Key::DownArrow,
            "left" => Key::LeftArrow,
            "right" => Key::RightArrow,
            // the page sends Ctrl for the viewer's Cmd/Ctrl: on a Mac that is Cmd
            "ctrl" | "control" | "cmd" | "win" | "meta" => Key::Meta,
            "alt" | "option" => Key::Option,
            "shift" => Key::Shift,
            "f1" => Key::F1, "f2" => Key::F2, "f3" => Key::F3, "f4" => Key::F4, "f5" => Key::F5, "f6" => Key::F6,
            "f7" => Key::F7, "f8" => Key::F8, "f9" => Key::F9, "f10" => Key::F10, "f11" => Key::F11, "f12" => Key::F12,
            k if k.chars().count() == 1 => Key::Unicode(k.chars().next()?),
            _ => return None,
        })
    }

    pub fn input(v: &Value) -> Result<(), String> {
        let mut g = ENIGO.lock().unwrap_or_else(|p| p.into_inner());
        if g.is_none() {
            *g = Some(Enigo::new(&Settings::default()).map_err(|e| format!("{e} (allow Accessibility for Kairo in System Settings → Privacy & Security)"))?);
        }
        let e = g.as_mut().unwrap();
        let (dw, dh) = e.main_display().map_err(|x| x.to_string())?;
        let at = |v: &Value| -> (i32, i32) {
            let x = v["x"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0);
            let y = v["y"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0);
            ((x * (dw - 1) as f64).round() as i32, (y * (dh - 1) as f64).round() as i32)
        };
        let err = |x: enigo::InputError| x.to_string();
        match v["t"].as_str().unwrap_or("") {
            "move" => {
                let (x, y) = at(v);
                e.move_mouse(x, y, Coordinate::Abs).map_err(err)
            }
            "click" => {
                let (x, y) = at(v);
                e.move_mouse(x, y, Coordinate::Abs).map_err(err)?;
                let b = if v["button"] == "right" { Button::Right } else { Button::Left };
                e.button(b, Direction::Click).map_err(err)?;
                if v["double"].as_bool().unwrap_or(false) {
                    e.button(b, Direction::Click).map_err(err)?;
                }
                Ok(())
            }
            "drag" => {
                let (a, b) = (at(&v["from"]), at(&v["to"]));
                e.move_mouse(a.0, a.1, Coordinate::Abs).map_err(err)?;
                e.button(Button::Left, Direction::Press).map_err(err)?;
                for i in 1..=10 {
                    let x = a.0 + (b.0 - a.0) * i / 10;
                    let y = a.1 + (b.1 - a.1) * i / 10;
                    e.move_mouse(x, y, Coordinate::Abs).map_err(err)?;
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
                e.button(Button::Left, Direction::Release).map_err(err)
            }
            // the page sends wheel notches up = positive; enigo scrolls down for positive lengths
            "scroll" => e.scroll(-(v["notches"].as_i64().unwrap_or(0).clamp(-20, 20) as i32), Axis::Vertical).map_err(err),
            "type" => {
                let t = v["text"].as_str().unwrap_or("");
                if t.chars().count() > 2000 { return Err("too much text at once".into()); }
                e.text(t).map_err(err)
            }
            "key" => {
                let combo = v["keys"].as_str().unwrap_or("").to_lowercase();
                let keys: Vec<Key> = combo.split('+').filter(|k| !k.is_empty()).map(|k| key_of(k).ok_or(format!("unknown key {k}"))).collect::<Result<_, _>>()?;
                let Some((last, mods)) = keys.split_last() else { return Ok(()) };
                for m in mods {
                    e.key(*m, Direction::Press).map_err(err)?;
                }
                let r = e.key(*last, Direction::Click).map_err(err);
                for m in mods.iter().rev() {
                    let _ = e.key(*m, Direction::Release);
                }
                r
            }
            _ => Ok(()),
        }
    }
}
