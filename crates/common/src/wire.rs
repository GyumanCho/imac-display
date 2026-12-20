//! Length-prefixed message framing: `u32 big-endian length | message bytes`.

use crate::proto::Message;
use std::io::{self, Read, Write};

/// Upper bound for one message (a 5K keyframe tile is far below this).
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

pub fn write_message<W: Write>(w: &mut W, msg: &Message) -> io::Result<()> {
    let body = msg.encode();
    w.write_all(&(body.len() as u32).to_be_bytes())?;
    w.write_all(&body)
}

pub fn read_message<R: Read>(r: &mut R) -> io::Result<Message> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("bad message length {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Message::decode(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Configures a TCP stream for low latency.
pub fn tune_socket(s: &std::net::TcpStream) -> io::Result<()> {
    s.set_nodelay(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::*;
    use std::net::{TcpListener, TcpStream};
    use std::thread;

    #[test]
    fn tcp_loopback_handshake_and_frames() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let rx = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            tune_socket(&s).unwrap();
            assert_eq!(
                read_message(&mut s).unwrap(),
                Message::Hello {
                    version: crate::PROTOCOL_VERSION
                }
            );
            write_message(
                &mut s,
                &Message::ReceiverInfo(ReceiverInfo {
                    model: "iMac15,1".into(),
                    panel_w: 5120,
                    panel_h: 2880,
                    scale: 2,
                    hevc_hw: false,
                }),
            )
            .unwrap();
            let mut frames = 0;
            loop {
                match read_message(&mut s).unwrap() {
                    Message::Frame { data, .. } => {
                        assert_eq!(data.len(), 1 << 20);
                        frames += 1
                    }
                    Message::Bye => break,
                    _ => {}
                }
            }
            frames
        });
        let mut s = TcpStream::connect(addr).unwrap();
        write_message(
            &mut s,
            &Message::Hello {
                version: crate::PROTOCOL_VERSION,
            },
        )
        .unwrap();
        let Message::ReceiverInfo(info) = read_message(&mut s).unwrap() else {
            panic!()
        };
        let cfg = crate::models::plan_stream(&info, &crate::models::Prefs::default());
        write_message(&mut s, &Message::StreamConfig(cfg)).unwrap();
        for i in 0..10 {
            write_message(
                &mut s,
                &Message::Frame {
                    tile: (i % 2) as u8,
                    seq: i,
                    pts_us: 0,
                    keyframe: i == 0,
                    data: vec![7; 1 << 20],
                },
            )
            .unwrap();
        }
        write_message(&mut s, &Message::Bye).unwrap();
        assert_eq!(rx.join().unwrap(), 10);
    }

    #[test]
    fn rejects_oversize() {
        let mut b: &[u8] = &[0xff, 0xff, 0xff, 0xff];
        assert!(read_message(&mut b).is_err());
    }
}
