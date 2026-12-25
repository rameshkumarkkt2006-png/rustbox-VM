use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod keysym {
    pub const BACKSPACE: u32 = 0xff08;
    pub const TAB: u32 = 0xff09;
    pub const RETURN: u32 = 0xff0d;
    pub const PAUSE: u32 = 0xff13;
    pub const SCROLL_LOCK: u32 = 0xff14;
    pub const ESCAPE: u32 = 0xff1b;
    pub const HOME: u32 = 0xff50;
    pub const LEFT: u32 = 0xff51;
    pub const UP: u32 = 0xff52;
    pub const RIGHT: u32 = 0xff53;
    pub const DOWN: u32 = 0xff54;
    pub const PAGE_UP: u32 = 0xff55;
    pub const PAGE_DOWN: u32 = 0xff56;
    pub const END: u32 = 0xff57;
    pub const PRINT: u32 = 0xff61;
    pub const INSERT: u32 = 0xff63;
    pub const MENU: u32 = 0xff67;
    pub const NUM_LOCK: u32 = 0xff7f;
    pub const F1: u32 = 0xffbe;
    pub const F2: u32 = 0xffbf;
    pub const F3: u32 = 0xffc0;
    pub const F4: u32 = 0xffc1;
    pub const F5: u32 = 0xffc2;
    pub const F6: u32 = 0xffc3;
    pub const F7: u32 = 0xffc4;
    pub const F8: u32 = 0xffc5;
    pub const F9: u32 = 0xffc6;
    pub const F10: u32 = 0xffc7;
    pub const F11: u32 = 0xffc8;
    pub const F12: u32 = 0xffc9;
    pub const SHIFT_L: u32 = 0xffe1;
    pub const SHIFT_R: u32 = 0xffe2;
    pub const CONTROL_L: u32 = 0xffe3;
    pub const CONTROL_R: u32 = 0xffe4;
    pub const CAPS_LOCK: u32 = 0xffe5;
    pub const ALT_L: u32 = 0xffe9;
    pub const ALT_R: u32 = 0xffea;
    pub const SUPER_L: u32 = 0xffeb;
    pub const SUPER_R: u32 = 0xffec;
    pub const DELETE: u32 = 0xffff;
    pub const SPACE: u32 = 0x0020;
}

#[derive(Clone, Default)]
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub generation: u64,
}

enum InputCmd {
    Pointer { x: u16, y: u16, button_mask: u8 },
    ClickAt { x: u16, y: u16, button_mask: u8 },
    DoubleClickAt { x: u16, y: u16, button_mask: u8 },
    Scroll { x: u16, y: u16, wheel_mask: u8 },
    Key { keysym: u32, down: bool },
    TapKey { keysym: u32 },
    KeyCombo { modifiers: Vec<u32>, key: u32 },
    SendText { text: String, shift_already_held: bool },
    ReleaseModifiers,
    Shutdown,
}

pub struct VncClient {
    pub fb: Arc<Mutex<Framebuffer>>,
    pub connected: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    writer: Arc<Mutex<Option<TcpStream>>>,
    input_tx: Sender<InputCmd>,
}

impl VncClient {
    pub fn connect(port: u16) -> Arc<Self> {
        let (input_tx, input_rx) = mpsc::channel::<InputCmd>();
        let client = Arc::new(Self {
            fb: Arc::new(Mutex::new(Framebuffer::default())),
            connected: Arc::new(AtomicBool::new(false)),
            stop_flag: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
            writer: Arc::new(Mutex::new(None)),
            input_tx,
        });

        // Dedicated non-blocking input sender thread so timed clicks, key taps,
        // combos, and text typing never stall the UI thread or coalesce to 0ms.
        let writer_ref = client.writer.clone();
        let connected_ref = client.connected.clone();
        let stop_ref = client.stop_flag.clone();
        std::thread::spawn(move || {
            while let Ok(cmd) = input_rx.recv() {
                if stop_ref.load(Ordering::Relaxed) {
                    break;
                }
                match cmd {
                    InputCmd::Shutdown => break,
                    InputCmd::Pointer { x, y, button_mask } => {
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, button_mask);
                    }
                    InputCmd::ClickAt { x, y, button_mask } => {
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, 0);
                        std::thread::sleep(Duration::from_millis(14));
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, button_mask);
                        std::thread::sleep(Duration::from_millis(24));
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, 0);
                    }
                    InputCmd::DoubleClickAt { x, y, button_mask } => {
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, 0);
                        std::thread::sleep(Duration::from_millis(12));
                        for i in 0..2 {
                            write_pointer_pkt(&writer_ref, &connected_ref, x, y, button_mask);
                            std::thread::sleep(Duration::from_millis(20));
                            write_pointer_pkt(&writer_ref, &connected_ref, x, y, 0);
                            if i == 0 {
                                std::thread::sleep(Duration::from_millis(40));
                            }
                        }
                    }
                    InputCmd::Scroll { x, y, wheel_mask } => {
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, wheel_mask);
                        std::thread::sleep(Duration::from_millis(10));
                        write_pointer_pkt(&writer_ref, &connected_ref, x, y, 0);
                    }
                    InputCmd::Key { keysym, down } => {
                        write_key_pkt(&writer_ref, &connected_ref, keysym, down);
                    }
                    InputCmd::TapKey { keysym } => {
                        write_key_pkt(&writer_ref, &connected_ref, keysym, true);
                        std::thread::sleep(Duration::from_millis(15));
                        write_key_pkt(&writer_ref, &connected_ref, keysym, false);
                    }
                    InputCmd::KeyCombo { modifiers, key } => {
                        for &m in &modifiers {
                            write_key_pkt(&writer_ref, &connected_ref, m, true);
                        }
                        if !modifiers.is_empty() {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        write_key_pkt(&writer_ref, &connected_ref, key, true);
                        std::thread::sleep(Duration::from_millis(20));
                        write_key_pkt(&writer_ref, &connected_ref, key, false);
                        if !modifiers.is_empty() {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        for &m in modifiers.iter().rev() {
                            write_key_pkt(&writer_ref, &connected_ref, m, false);
                        }
                    }
                    InputCmd::SendText {
                        text,
                        shift_already_held,
                    } => {
                        send_text_impl(&writer_ref, &connected_ref, &text, shift_already_held);
                    }
                    InputCmd::ReleaseModifiers => {
                        for sym in [
                            keysym::SHIFT_L,
                            keysym::SHIFT_R,
                            keysym::CONTROL_L,
                            keysym::CONTROL_R,
                            keysym::ALT_L,
                            keysym::ALT_R,
                            keysym::SUPER_L,
                            keysym::SUPER_R,
                        ] {
                            write_key_pkt(&writer_ref, &connected_ref, sym, false);
                        }
                    }
                }
            }
        });

        let c = client.clone();
        std::thread::spawn(move || {
            let addr = format!("127.0.0.1:{port}");
            let Ok(sock_addr) = addr.parse() else {
                return;
            };
            while !c.stop_flag.load(Ordering::Relaxed) {
                let mut stream = None;
                while !c.stop_flag.load(Ordering::Relaxed) {
                    if let Ok(s) = TcpStream::connect_timeout(&sock_addr, Duration::from_millis(300))
                    {
                        stream = Some(s);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                let Some(mut s) = stream else {
                    break;
                };
                let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
                let _ = s.set_nodelay(true);

                if run_rfb_loop(&mut s, &c).is_err() {
                    c.connected.store(false, Ordering::Relaxed);
                }
                if let Ok(mut guard) = c.writer.lock() {
                    *guard = None;
                }
                c.connected.store(false, Ordering::Relaxed);
                if !c.stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        });
        client
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn disconnect(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.connected.store(false, Ordering::Relaxed);
        let _ = self.input_tx.send(InputCmd::Shutdown);
        if let Ok(mut guard) = self.writer.lock() {
            *guard = None;
        }
    }

    pub fn send_pointer(&self, x: u16, y: u16, button_mask: u8) {
        let _ = self.input_tx.send(InputCmd::Pointer { x, y, button_mask });
    }

    pub fn send_key(&self, keysym: u32, down: bool) {
        let _ = self.input_tx.send(InputCmd::Key { keysym, down });
    }

    pub fn tap_key(&self, keysym: u32) {
        let _ = self.input_tx.send(InputCmd::TapKey { keysym });
    }

    pub fn send_combo(&self, modifiers: &[u32], key: u32) {
        let _ = self.input_tx.send(InputCmd::KeyCombo {
            modifiers: modifiers.to_vec(),
            key,
        });
    }

    pub fn click_at(&self, x: u16, y: u16, button_mask: u8) {
        let _ = self.input_tx.send(InputCmd::ClickAt { x, y, button_mask });
    }

    pub fn double_click_at(&self, x: u16, y: u16, button_mask: u8) {
        let _ = self
            .input_tx
            .send(InputCmd::DoubleClickAt { x, y, button_mask });
    }

    pub fn scroll_at(&self, x: u16, y: u16, wheel_mask: u8) {
        let _ = self.input_tx.send(InputCmd::Scroll { x, y, wheel_mask });
    }

    pub fn send_text(&self, text: &str) {
        self.send_text_with_shift(text, false);
    }

    pub fn send_text_with_shift(&self, text: &str, shift_already_held: bool) {
        if text.is_empty() {
            return;
        }
        let _ = self.input_tx.send(InputCmd::SendText {
            text: text.to_string(),
            shift_already_held,
        });
    }

    pub fn release_modifiers(&self) {
        let _ = self.input_tx.send(InputCmd::ReleaseModifiers);
    }
}

pub fn encode_pointer_packet(x: u16, y: u16, button_mask: u8) -> [u8; 6] {
    let mut pkt = [0u8; 6];
    pkt[0] = 5; // PointerEvent
    pkt[1] = button_mask;
    pkt[2..4].copy_from_slice(&x.to_be_bytes());
    pkt[4..6].copy_from_slice(&y.to_be_bytes());
    pkt
}

pub fn encode_key_packet(keysym: u32, down: bool) -> [u8; 8] {
    let mut pkt = [0u8; 8];
    pkt[0] = 4; // KeyEvent
    pkt[1] = if down { 1 } else { 0 };
    pkt[4..8].copy_from_slice(&keysym.to_be_bytes());
    pkt
}

fn write_pointer_pkt(
    writer: &Arc<Mutex<Option<TcpStream>>>,
    connected: &Arc<AtomicBool>,
    x: u16,
    y: u16,
    button_mask: u8,
) {
    let pkt = encode_pointer_packet(x, y, button_mask);
    write_raw_pkt(writer, connected, &pkt);
}

fn write_key_pkt(
    writer: &Arc<Mutex<Option<TcpStream>>>,
    connected: &Arc<AtomicBool>,
    keysym: u32,
    down: bool,
) {
    let pkt = encode_key_packet(keysym, down);
    write_raw_pkt(writer, connected, &pkt);
}

fn write_raw_pkt(
    writer: &Arc<Mutex<Option<TcpStream>>>,
    connected: &Arc<AtomicBool>,
    pkt: &[u8],
) {
    if let Ok(mut guard) = writer.lock() {
        if let Some(s) = guard.as_mut() {
            if s.write_all(pkt).is_err() {
                *guard = None;
                connected.store(false, Ordering::Relaxed);
            }
        }
    }
}

fn send_text_impl(
    writer: &Arc<Mutex<Option<TcpStream>>>,
    connected: &Arc<AtomicBool>,
    text: &str,
    shift_already_held: bool,
) {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            write_key_pkt(writer, connected, keysym::RETURN, true);
            std::thread::sleep(Duration::from_millis(8));
            write_key_pkt(writer, connected, keysym::RETURN, false);
            std::thread::sleep(Duration::from_millis(6));
        } else if ch == '\n' {
            write_key_pkt(writer, connected, keysym::RETURN, true);
            std::thread::sleep(Duration::from_millis(8));
            write_key_pkt(writer, connected, keysym::RETURN, false);
            std::thread::sleep(Duration::from_millis(6));
        } else if ch == '\t' {
            write_key_pkt(writer, connected, keysym::TAB, true);
            std::thread::sleep(Duration::from_millis(8));
            write_key_pkt(writer, connected, keysym::TAB, false);
            std::thread::sleep(Duration::from_millis(6));
        } else if ch == '\x08' {
            write_key_pkt(writer, connected, keysym::BACKSPACE, true);
            std::thread::sleep(Duration::from_millis(8));
            write_key_pkt(writer, connected, keysym::BACKSPACE, false);
            std::thread::sleep(Duration::from_millis(6));
        } else if ch == '\x7f' {
            write_key_pkt(writer, connected, keysym::DELETE, true);
            std::thread::sleep(Duration::from_millis(8));
            write_key_pkt(writer, connected, keysym::DELETE, false);
            std::thread::sleep(Duration::from_millis(6));
        } else if let Some(sym) = char_to_keysym(ch) {
            let needs_shift = char_requires_shift(ch);
            if needs_shift && !shift_already_held {
                write_key_pkt(writer, connected, keysym::SHIFT_L, true);
                std::thread::sleep(Duration::from_millis(4));
            }
            write_key_pkt(writer, connected, sym, true);
            std::thread::sleep(Duration::from_millis(6));
            write_key_pkt(writer, connected, sym, false);
            if needs_shift && !shift_already_held {
                std::thread::sleep(Duration::from_millis(4));
                write_key_pkt(writer, connected, keysym::SHIFT_L, false);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}

pub fn char_requires_shift(ch: char) -> bool {
    ch.is_ascii_uppercase()
        || matches!(
            ch,
            '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '_' | '+' | '{' | '}'
                | '|' | ':' | '"' | '<' | '>' | '?' | '~'
        )
}

pub fn char_to_keysym(ch: char) -> Option<u32> {
    match ch {
        '\n' | '\r' => return Some(keysym::RETURN),
        '\t' => return Some(keysym::TAB),
        '\x08' => return Some(keysym::BACKSPACE),
        '\x7f' => return Some(keysym::DELETE),
        _ => {}
    }
    let code = ch as u32;
    if (0x20..=0x7e).contains(&code) {
        Some(code)
    } else if code >= 0xa0 {
        Some(0x0100_0000 | code)
    } else {
        None
    }
}

fn run_rfb_loop(s: &mut TcpStream, client: &VncClient) -> std::io::Result<()> {
    // 1. Server ProtocolVersion (12 bytes)
    let mut ver = [0u8; 12];
    s.read_exact(&mut ver)?;
    s.write_all(b"RFB 003.008\n")?;

    // 2. Security handshake
    let mut num_sec = [0u8; 1];
    s.read_exact(&mut num_sec)?;
    if num_sec[0] == 0 {
        return Err(std::io::Error::other("RFB security rejected"));
    }
    let mut sec_types = vec![0u8; num_sec[0] as usize];
    s.read_exact(&mut sec_types)?;
    if !sec_types.contains(&1) {
        return Err(std::io::Error::other("No None security type"));
    }
    s.write_all(&[1u8])?; // Select None auth
    let mut sec_res = [0u8; 4];
    s.read_exact(&mut sec_res)?;
    if u32::from_be_bytes(sec_res) != 0 {
        return Err(std::io::Error::other("Auth failed"));
    }

    // 3. ClientInit (shared = 1)
    s.write_all(&[1u8])?;

    // 4. ServerInit
    let mut init = [0u8; 24];
    s.read_exact(&mut init)?;
    let mut width = u16::from_be_bytes([init[0], init[1]]) as usize;
    let mut height = u16::from_be_bytes([init[2], init[3]]) as usize;
    let name_len = u32::from_be_bytes([init[20], init[21], init[22], init[23]]) as usize;
    let mut remaining_name = name_len;
    let mut discard = [0u8; 512];
    while remaining_name > 0 {
        let chunk = remaining_name.min(discard.len());
        s.read_exact(&mut discard[..chunk])?;
        remaining_name -= chunk;
    }

    // SetPixelFormat: 32bpp RGBA8888 little-endian
    let mut spf = [0u8; 20];
    spf[0] = 0; // SetPixelFormat
    spf[4] = 32; // bpp
    spf[5] = 24; // depth
    spf[6] = 0; // big_endian = false
    spf[7] = 1; // true_color = true
    spf[8..10].copy_from_slice(&255u16.to_be_bytes()); // red max
    spf[10..12].copy_from_slice(&255u16.to_be_bytes()); // green max
    spf[12..14].copy_from_slice(&255u16.to_be_bytes()); // blue max
    spf[14] = 0; // red shift
    spf[15] = 8; // green shift
    spf[16] = 16; // blue shift
    s.write_all(&spf)?;

    // SetEncodings: Raw (0), CopyRect (1), DesktopSize (-223)
    let mut enc = [0u8; 16];
    enc[0] = 2;
    enc[2..4].copy_from_slice(&3u16.to_be_bytes());
    enc[4..8].copy_from_slice(&0i32.to_be_bytes());
    enc[8..12].copy_from_slice(&1i32.to_be_bytes());
    enc[12..16].copy_from_slice(&(-223i32).to_be_bytes());
    s.write_all(&enc)?;

    if let Ok(mut fb) = client.fb.lock() {
        fb.width = width.max(1);
        fb.height = height.max(1);
        fb.rgba = vec![0u8; fb.width * fb.height * 4];
        fb.generation += 1;
    }

    // Only expose the writer socket AFTER handshake completes so input events
    // cannot corrupt RFB negotiation.
    if let Ok(w) = s.try_clone() {
        if let Ok(mut guard) = client.writer.lock() {
            *guard = Some(w);
        }
    }
    client.connected.store(true, Ordering::Relaxed);

    let mut incremental = false;
    while !client.stop_flag.load(Ordering::Relaxed) {
        if client.paused.load(Ordering::Relaxed) {
            incremental = false;
            std::thread::sleep(Duration::from_millis(150));
            continue;
        }
        // Request FramebufferUpdate
        let mut req = [0u8; 10];
        req[0] = 3;
        req[1] = if incremental { 1 } else { 0 };
        req[6..8].copy_from_slice(&(width as u16).to_be_bytes());
        req[8..10].copy_from_slice(&(height as u16).to_be_bytes());
        s.write_all(&req)?;
        incremental = true;

        let mut msg_type = [0u8; 1];
        match s.read_exact(&mut msg_type) {
            Ok(()) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }

        match msg_type[0] {
            0 => {
                let mut hdr = [0u8; 3];
                s.read_exact(&mut hdr)?;
                let rects = u16::from_be_bytes([hdr[1], hdr[2]]);
                for _ in 0..rects {
                    let mut r = [0u8; 12];
                    s.read_exact(&mut r)?;
                    let rx = u16::from_be_bytes([r[0], r[1]]) as usize;
                    let ry = u16::from_be_bytes([r[2], r[3]]) as usize;
                    let rw = u16::from_be_bytes([r[4], r[5]]) as usize;
                    let rh = u16::from_be_bytes([r[6], r[7]]) as usize;
                    let enc_type = i32::from_be_bytes([r[8], r[9], r[10], r[11]]);

                    if enc_type == -223 {
                        width = rw.max(1);
                        height = rh.max(1);
                        if let Ok(mut fb) = client.fb.lock() {
                            fb.width = width;
                            fb.height = height;
                            fb.rgba.resize(width * height * 4, 0);
                            fb.generation += 1;
                        }
                        incremental = false;
                    } else if enc_type == 0 {
                        let mut pixels = vec![0u8; rw * rh * 4];
                        s.read_exact(&mut pixels)?;
                        for px in pixels.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                        if let Ok(mut fb) = client.fb.lock() {
                            for row in 0..rh {
                                let dy = ry + row;
                                if dy >= fb.height {
                                    break;
                                }
                                let copy_w = rw.min(fb.width.saturating_sub(rx));
                                let src_off = row * rw * 4;
                                let dst_off = (dy * fb.width + rx) * 4;
                                fb.rgba[dst_off..dst_off + copy_w * 4]
                                    .copy_from_slice(&pixels[src_off..src_off + copy_w * 4]);
                            }
                            fb.generation += 1;
                        }
                    } else if enc_type == 1 {
                        let mut src = [0u8; 4];
                        s.read_exact(&mut src)?;
                        let sx = u16::from_be_bytes([src[0], src[1]]) as usize;
                        let sy = u16::from_be_bytes([src[2], src[3]]) as usize;
                        if let Ok(mut fb) = client.fb.lock() {
                            let copy_w = rw
                                .min(fb.width.saturating_sub(rx))
                                .min(fb.width.saturating_sub(sx));
                            let copy_h = rh
                                .min(fb.height.saturating_sub(ry))
                                .min(fb.height.saturating_sub(sy));
                            if copy_w > 0 && copy_h > 0 {
                                let mut tmp = vec![0u8; copy_w * copy_h * 4];
                                for row in 0..copy_h {
                                    let src_off = ((sy + row) * fb.width + sx) * 4;
                                    let tmp_off = row * copy_w * 4;
                                    tmp[tmp_off..tmp_off + copy_w * 4]
                                        .copy_from_slice(&fb.rgba[src_off..src_off + copy_w * 4]);
                                }
                                for row in 0..copy_h {
                                    let dst_off = ((ry + row) * fb.width + rx) * 4;
                                    let tmp_off = row * copy_w * 4;
                                    fb.rgba[dst_off..dst_off + copy_w * 4]
                                        .copy_from_slice(&tmp[tmp_off..tmp_off + copy_w * 4]);
                                }
                                fb.generation += 1;
                            }
                        }
                    } else {
                        return Err(std::io::Error::other(format!(
                            "Unsupported RFB encoding: {enc_type}"
                        )));
                    }
                }
            }
            1 => {
                // SetColourMapEntries: skip
                let mut hdr = [0u8; 5];
                s.read_exact(&mut hdr)?;
                let n = u16::from_be_bytes([hdr[3], hdr[4]]) as usize;
                let mut skip = vec![0u8; n * 6];
                s.read_exact(&mut skip)?;
            }
            2 => {} // Bell
            3 => {
                // ServerCutText
                let mut hdr = [0u8; 7];
                s.read_exact(&mut hdr)?;
                let mut len = u32::from_be_bytes([hdr[3], hdr[4], hdr[5], hdr[6]]) as usize;
                let mut buf = [0u8; 1024];
                while len > 0 {
                    let chunk = len.min(buf.len());
                    s.read_exact(&mut buf[..chunk])?;
                    len -= chunk;
                }
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(45));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_rfb_pointer_and_key_packets() {
        let p = encode_pointer_packet(320, 240, 5);
        assert_eq!(p, [5, 5, 0x01, 0x40, 0x00, 0xf0]);

        let k_down = encode_key_packet(keysym::CONTROL_L, true);
        assert_eq!(k_down, [4, 1, 0, 0, 0x00, 0x00, 0xff, 0xe3]);

        let k_up = encode_key_packet(keysym::DELETE, false);
        assert_eq!(k_up, [4, 0, 0, 0, 0x00, 0x00, 0xff, 0xff]);
    }

    #[test]
    fn maps_characters_and_control_chars_to_keysyms() {
        assert_eq!(char_to_keysym('a'), Some(0x61));
        assert_eq!(char_to_keysym(' '), Some(keysym::SPACE));
        assert_eq!(char_to_keysym('\n'), Some(keysym::RETURN));
        assert_eq!(char_to_keysym('\t'), Some(keysym::TAB));
        assert_eq!(char_to_keysym('\x08'), Some(keysym::BACKSPACE));
        assert!(char_requires_shift('A'));
        assert!(char_requires_shift('!'));
        assert!(!char_requires_shift('a'));
    }
}
