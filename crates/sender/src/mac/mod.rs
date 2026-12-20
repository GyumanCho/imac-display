//! macOS implementation of the sender.

mod capture;
mod cf;
mod encoder;
mod input;
mod virtual_display;

use std::io::BufWriter;
use std::net::TcpStream;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use common::models;
use common::proto::Message;
use common::wire::{read_message, tune_socket, write_message};

use crate::args::Args;

pub fn run(args: Args) -> Result<(), String> {
    println!("connecting to {} ...", args.addr);
    let stream =
        TcpStream::connect(&args.addr).map_err(|e| format!("connect {}: {e}", args.addr))?;
    tune_socket(&stream).map_err(|e| e.to_string())?;
    let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
    let mut writer =
        BufWriter::with_capacity(1 << 20, stream.try_clone().map_err(|e| e.to_string())?);

    write_message(
        &mut writer,
        &Message::Hello {
            version: common::PROTOCOL_VERSION,
        },
    )
    .map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut writer).map_err(|e| e.to_string())?;
    let info = match read_message(&mut reader).map_err(|e| e.to_string())? {
        Message::ReceiverInfo(i) => i,
        m => return Err(format!("unexpected handshake message {m:?}")),
    };
    let cfg = models::plan_stream(&info, &args.prefs);
    let model = models::lookup(&info.model)
        .map(|m| m.name)
        .unwrap_or("unknown model");
    println!(
        "receiver: {} ({model}) -> {}x{} @{}x, {:?}, {} fps, {} tile(s), {} Mbps",
        info.model,
        cfg.width,
        cfg.height,
        cfg.scale,
        cfg.codec,
        cfg.fps,
        cfg.tiles.len(),
        cfg.bitrate_bps / 1_000_000
    );
    write_message(&mut writer, &Message::StreamConfig(cfg.clone())).map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut writer).map_err(|e| e.to_string())?;

    // 1. Extended display
    let diag = if cfg.width >= 2560 && cfg.height >= 1440 && cfg.width != 4096 {
        27.0
    } else {
        21.5
    };
    let vd = virtual_display::create(
        &format!("iMac ({})", info.model),
        cfg.width,
        cfg.height,
        cfg.scale,
        cfg.fps,
        diag,
    )?;
    println!("virtual display {} created", vd.id);

    // 2. Network writer: frames from all encoders go through one bounded queue.
    let (tx, rx) = mpsc::sync_channel::<Message>(4 * cfg.tiles.len());
    let writer_thread = thread::spawn(move || {
        for msg in rx {
            let bye = matches!(msg, Message::Bye);
            if write_message(&mut writer, &msg).is_err()
                || std::io::Write::flush(&mut writer).is_err()
                || bye
            {
                break;
            }
        }
    });

    // 3. One encoder + capture stream per tile
    let display = capture::find_display(vd.id, Duration::from_secs(5))?;
    let mut encoders = Vec::new();
    let mut captures = Vec::new();
    for (i, tile) in cfg.tiles.iter().enumerate() {
        let enc = Arc::new(encoder::Encoder::new(
            i as u8,
            cfg.codec,
            tile.w,
            tile.h,
            cfg.fps,
            cfg.bitrate_bps / cfg.tiles.len() as u64,
            tx.clone(),
        )?);
        captures.push(capture::start_tile(
            &display,
            *tile,
            cfg.scale,
            cfg.fps,
            enc.clone(),
        )?);
        encoders.push(enc);
    }
    println!("streaming. Press Ctrl+C to stop.");

    // 4. Control/input loop on this thread
    let mut injector = input::Injector::new(vd.id);
    let result = loop {
        match read_message(&mut reader) {
            Ok(Message::Input(ev)) => injector.inject(ev),
            Ok(Message::RequestKeyframe) => encoders.iter().for_each(|e| e.request_keyframe()),
            Ok(Message::Ping { t_us }) => {
                let _ = tx.send(Message::Pong { t_us });
            }
            Ok(Message::Bye) => break Ok(()),
            Ok(_) => {}
            Err(e) => break Err(format!("connection closed: {e}")),
        }
    };
    drop(captures);
    drop(encoders);
    let _ = tx.send(Message::Bye);
    drop(tx);
    let _ = writer_thread.join();
    drop(vd);
    result
}
