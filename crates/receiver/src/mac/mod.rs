//! macOS implementation of the receiver (x86_64, macOS 10.15+, every iMac
//! from late 2012 to late 2015).

mod decoder;
mod input;
mod sys;
mod ui;

use std::io::{BufReader, BufWriter, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;

use common::proto::{Message, ReceiverInfo, StreamConfig};
use common::wire::{read_message, tune_socket, write_message};
use objc2_core_foundation::CFRetained;
use objc2_core_media::kCMVideoCodecType_HEVC;
use objc2_core_media::CMFormatDescription;
use objc2_video_toolbox::VTIsHardwareDecodeSupported;

/// Write half of the current connection (input events, keyframe requests).
static CONN: Mutex<Option<BufWriter<TcpStream>>> = Mutex::new(None);

pub fn send(msg: &Message) {
    if let Ok(mut g) = CONN.lock() {
        if let Some(w) = g.as_mut() {
            if write_message(w, msg).and_then(|_| w.flush()).is_err() {
                *g = None;
            }
        }
    }
}

pub fn run(port: u16) {
    sys::prevent_display_sleep();
    let app = ui::App::start();
    let info = receiver_info(app.panel);
    println!("receiver {info:?}, listening on port {port}");
    thread::spawn(move || serve(port, info));
    app.run();
}

fn receiver_info(panel: (u32, u32, u32)) -> ReceiverInfo {
    ReceiverInfo {
        model: sys::hw_model(),
        panel_w: panel.0,
        panel_h: panel.1,
        scale: panel.2,
        hevc_hw: unsafe { VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC) },
    }
}

fn serve(port: u16, info: ReceiverInfo) {
    let listener = match TcpListener::bind(("0.0.0.0", port)) {
        Ok(l) => l,
        Err(e) => {
            ui::set_status(format!("Cannot listen on port {port}: {e}"));
            return;
        }
    };
    loop {
        ui::show_waiting(port);
        let Ok((stream, peer)) = listener.accept() else {
            continue;
        };
        println!("connection from {peer}");
        let r = session(stream, &info);
        println!("session ended: {r:?}");
        *CONN.lock().unwrap() = None;
        ui::stop_stream();
    }
}

fn session(stream: TcpStream, info: &ReceiverInfo) -> std::io::Result<()> {
    tune_socket(&stream)?;
    let mut reader = BufReader::with_capacity(1 << 20, stream.try_clone()?);
    *CONN.lock().unwrap() = Some(BufWriter::new(stream));

    match read_message(&mut reader)? {
        Message::Hello { version } if version == common::PROTOCOL_VERSION => {}
        m => {
            return Err(std::io::Error::other(format!("bad hello {m:?}")));
        }
    }
    send(&Message::ReceiverInfo(info.clone()));

    let mut cfg: Option<StreamConfig> = None;
    let mut formats: Vec<Option<CFRetained<CMFormatDescription>>> = Vec::new();
    let mut waiting_key: Vec<bool> = Vec::new();
    loop {
        match read_message(&mut reader)? {
            Message::StreamConfig(c) => {
                println!("stream {c:?}");
                formats = (0..c.tiles.len()).map(|_| None).collect();
                waiting_key = vec![true; c.tiles.len()];
                ui::start_stream(c.clone());
                cfg = Some(c);
            }
            Message::ParamSets { tile, codec, sets } => {
                if let Some(f) = formats.get_mut(tile as usize) {
                    *f = decoder::format_description(codec, &sets);
                }
            }
            Message::Frame {
                tile,
                keyframe,
                data,
                ..
            } => {
                let t = tile as usize;
                let Some(Some(desc)) = formats.get(t) else {
                    continue;
                };
                if waiting_key[t] && !keyframe {
                    continue;
                }
                waiting_key[t] = false;
                match decoder::sample_buffer(desc, &data) {
                    Some(sb) => {
                        if !ui::enqueue(t, &sb) {
                            waiting_key[t] = true;
                            send(&Message::RequestKeyframe);
                        }
                    }
                    None => send(&Message::RequestKeyframe),
                }
            }
            Message::Ping { t_us } => send(&Message::Pong { t_us }),
            Message::Bye => return Ok(()),
            _ => {}
        }
        let _ = &cfg;
    }
}
