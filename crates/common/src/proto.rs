//! Wire messages. Encoding: `u8 tag` followed by big-endian fields.
//! Byte strings are `u32 len + bytes`, strings are UTF-8 byte strings.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Codec {
    H264 = 0,
    Hevc = 1,
}

impl Codec {
    fn from_u8(v: u8) -> Result<Self, DecodeError> {
        match v {
            0 => Ok(Codec::H264),
            1 => Ok(Codec::Hevc),
            _ => Err(DecodeError::BadValue("codec")),
        }
    }
}

/// A rectangle of the virtual display, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// What the iMac reports about itself right after connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiverInfo {
    /// `sysctl hw.model`, e.g. `iMac15,1`.
    pub model: String,
    /// Native panel size in pixels.
    pub panel_w: u32,
    pub panel_h: u32,
    /// Backing scale factor of the main screen (1 or 2).
    pub scale: u32,
    /// `VTIsHardwareDecodeSupported(HEVC)` on the receiver.
    pub hevc_hw: bool,
}

/// The stream the sender decided on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamConfig {
    pub codec: Codec,
    pub fps: u32,
    /// Virtual display size in pixels (= panel size).
    pub width: u32,
    pub height: u32,
    /// HiDPI (Retina) scale of the virtual display, 1 or 2.
    pub scale: u32,
    /// Each tile is captured, encoded and decoded independently.
    pub tiles: Vec<Rect>,
    pub bitrate_bps: u64,
}

/// Input captured on the iMac, injected on the MacBook.
/// Coordinates are normalized to 0.0..=1.0 over the whole virtual display,
/// origin top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    MouseMove {
        x: f32,
        y: f32,
        buttons: u8,
    },
    MouseButton {
        x: f32,
        y: f32,
        button: u8,
        down: bool,
        clicks: u8,
    },
    Scroll {
        dx: f32,
        dy: f32,
        precise: bool,
    },
    Key {
        keycode: u16,
        down: bool,
        flags: u64,
    },
    Flags {
        flags: u64,
    },
}

#[derive(Clone, PartialEq)]
pub enum Message {
    Hello {
        version: u16,
    },
    ReceiverInfo(ReceiverInfo),
    StreamConfig(StreamConfig),
    /// SPS/PPS (H.264) or VPS/SPS/PPS (HEVC) for one tile, without start codes.
    ParamSets {
        tile: u8,
        codec: Codec,
        sets: Vec<Vec<u8>>,
    },
    /// One encoded frame for one tile: AVCC/HVCC (4-byte length prefixed NAL units).
    Frame {
        tile: u8,
        seq: u32,
        pts_us: u64,
        keyframe: bool,
        data: Vec<u8>,
    },
    Input(InputEvent),
    RequestKeyframe,
    Ping {
        t_us: u64,
    },
    Pong {
        t_us: u64,
    },
    Bye,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Frame {
                tile,
                seq,
                keyframe,
                data,
                ..
            } => write!(
                f,
                "Frame{{tile:{tile} seq:{seq} key:{keyframe} {}B}}",
                data.len()
            ),
            Message::Hello { version } => write!(f, "Hello{{v{version}}}"),
            Message::ReceiverInfo(i) => write!(f, "{i:?}"),
            Message::StreamConfig(c) => write!(f, "{c:?}"),
            Message::ParamSets { tile, codec, sets } => {
                write!(f, "ParamSets{{tile:{tile} {codec:?} n:{}}}", sets.len())
            }
            Message::Input(e) => write!(f, "{e:?}"),
            Message::RequestKeyframe => write!(f, "RequestKeyframe"),
            Message::Ping { t_us } => write!(f, "Ping{{{t_us}}}"),
            Message::Pong { t_us } => write!(f, "Pong{{{t_us}}}"),
            Message::Bye => write!(f, "Bye"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    UnknownTag(u8),
    BadValue(&'static str),
    TrailingBytes,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecodeError {}

mod tag {
    pub const HELLO: u8 = 1;
    pub const RECEIVER_INFO: u8 = 2;
    pub const STREAM_CONFIG: u8 = 3;
    pub const PARAM_SETS: u8 = 4;
    pub const FRAME: u8 = 5;
    pub const INPUT: u8 = 6;
    pub const REQUEST_KEYFRAME: u8 = 7;
    pub const PING: u8 = 8;
    pub const PONG: u8 = 9;
    pub const BYE: u8 = 10;

    pub const IN_MOVE: u8 = 1;
    pub const IN_BUTTON: u8 = 2;
    pub const IN_SCROLL: u8 = 3;
    pub const IN_KEY: u8 = 4;
    pub const IN_FLAGS: u8 = 5;
}

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn bool(&mut self, v: bool) {
        self.0.push(v as u8)
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v)
    }
}

struct R<'a>(&'a [u8]);
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.0.len() < n {
            return Err(DecodeError::Truncated);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, DecodeError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DecodeError::BadValue("bool")),
        }
    }
    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, DecodeError> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, DecodeError> {
        Ok(f32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Result<Vec<u8>, DecodeError> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn string(&mut self) -> Result<String, DecodeError> {
        String::from_utf8(self.bytes()?).map_err(|_| DecodeError::BadValue("utf8"))
    }
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = W(Vec::with_capacity(match self {
            Message::Frame { data, .. } => data.len() + 32,
            _ => 64,
        }));
        match self {
            Message::Hello { version } => {
                w.u8(tag::HELLO);
                w.u16(*version);
            }
            Message::ReceiverInfo(i) => {
                w.u8(tag::RECEIVER_INFO);
                w.bytes(i.model.as_bytes());
                w.u32(i.panel_w);
                w.u32(i.panel_h);
                w.u32(i.scale);
                w.bool(i.hevc_hw);
            }
            Message::StreamConfig(c) => {
                w.u8(tag::STREAM_CONFIG);
                w.u8(c.codec as u8);
                w.u32(c.fps);
                w.u32(c.width);
                w.u32(c.height);
                w.u32(c.scale);
                w.u64(c.bitrate_bps);
                w.u8(c.tiles.len() as u8);
                for t in &c.tiles {
                    w.u32(t.x);
                    w.u32(t.y);
                    w.u32(t.w);
                    w.u32(t.h);
                }
            }
            Message::ParamSets { tile, codec, sets } => {
                w.u8(tag::PARAM_SETS);
                w.u8(*tile);
                w.u8(*codec as u8);
                w.u8(sets.len() as u8);
                for s in sets {
                    w.bytes(s);
                }
            }
            Message::Frame {
                tile,
                seq,
                pts_us,
                keyframe,
                data,
            } => {
                w.u8(tag::FRAME);
                w.u8(*tile);
                w.u32(*seq);
                w.u64(*pts_us);
                w.bool(*keyframe);
                w.bytes(data);
            }
            Message::Input(e) => {
                w.u8(tag::INPUT);
                match *e {
                    InputEvent::MouseMove { x, y, buttons } => {
                        w.u8(tag::IN_MOVE);
                        w.f32(x);
                        w.f32(y);
                        w.u8(buttons);
                    }
                    InputEvent::MouseButton {
                        x,
                        y,
                        button,
                        down,
                        clicks,
                    } => {
                        w.u8(tag::IN_BUTTON);
                        w.f32(x);
                        w.f32(y);
                        w.u8(button);
                        w.bool(down);
                        w.u8(clicks);
                    }
                    InputEvent::Scroll { dx, dy, precise } => {
                        w.u8(tag::IN_SCROLL);
                        w.f32(dx);
                        w.f32(dy);
                        w.bool(precise);
                    }
                    InputEvent::Key {
                        keycode,
                        down,
                        flags,
                    } => {
                        w.u8(tag::IN_KEY);
                        w.u16(keycode);
                        w.bool(down);
                        w.u64(flags);
                    }
                    InputEvent::Flags { flags } => {
                        w.u8(tag::IN_FLAGS);
                        w.u64(flags);
                    }
                }
            }
            Message::RequestKeyframe => w.u8(tag::REQUEST_KEYFRAME),
            Message::Ping { t_us } => {
                w.u8(tag::PING);
                w.u64(*t_us);
            }
            Message::Pong { t_us } => {
                w.u8(tag::PONG);
                w.u64(*t_us);
            }
            Message::Bye => w.u8(tag::BYE),
        }
        w.0
    }

    pub fn decode(buf: &[u8]) -> Result<Message, DecodeError> {
        let mut r = R(buf);
        let msg = match r.u8()? {
            tag::HELLO => Message::Hello { version: r.u16()? },
            tag::RECEIVER_INFO => Message::ReceiverInfo(ReceiverInfo {
                model: r.string()?,
                panel_w: r.u32()?,
                panel_h: r.u32()?,
                scale: r.u32()?,
                hevc_hw: r.bool()?,
            }),
            tag::STREAM_CONFIG => {
                let codec = Codec::from_u8(r.u8()?)?;
                let fps = r.u32()?;
                let width = r.u32()?;
                let height = r.u32()?;
                let scale = r.u32()?;
                let bitrate_bps = r.u64()?;
                let n = r.u8()?;
                let mut tiles = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    tiles.push(Rect {
                        x: r.u32()?,
                        y: r.u32()?,
                        w: r.u32()?,
                        h: r.u32()?,
                    });
                }
                Message::StreamConfig(StreamConfig {
                    codec,
                    fps,
                    width,
                    height,
                    scale,
                    tiles,
                    bitrate_bps,
                })
            }
            tag::PARAM_SETS => {
                let tile = r.u8()?;
                let codec = Codec::from_u8(r.u8()?)?;
                let n = r.u8()?;
                let mut sets = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    sets.push(r.bytes()?);
                }
                Message::ParamSets { tile, codec, sets }
            }
            tag::FRAME => Message::Frame {
                tile: r.u8()?,
                seq: r.u32()?,
                pts_us: r.u64()?,
                keyframe: r.bool()?,
                data: r.bytes()?,
            },
            tag::INPUT => Message::Input(match r.u8()? {
                tag::IN_MOVE => InputEvent::MouseMove {
                    x: r.f32()?,
                    y: r.f32()?,
                    buttons: r.u8()?,
                },
                tag::IN_BUTTON => InputEvent::MouseButton {
                    x: r.f32()?,
                    y: r.f32()?,
                    button: r.u8()?,
                    down: r.bool()?,
                    clicks: r.u8()?,
                },
                tag::IN_SCROLL => InputEvent::Scroll {
                    dx: r.f32()?,
                    dy: r.f32()?,
                    precise: r.bool()?,
                },
                tag::IN_KEY => InputEvent::Key {
                    keycode: r.u16()?,
                    down: r.bool()?,
                    flags: r.u64()?,
                },
                tag::IN_FLAGS => InputEvent::Flags { flags: r.u64()? },
                t => return Err(DecodeError::UnknownTag(t)),
            }),
            tag::REQUEST_KEYFRAME => Message::RequestKeyframe,
            tag::PING => Message::Ping { t_us: r.u64()? },
            tag::PONG => Message::Pong { t_us: r.u64()? },
            tag::BYE => Message::Bye,
            t => return Err(DecodeError::UnknownTag(t)),
        };
        if !r.0.is_empty() {
            return Err(DecodeError::TrailingBytes);
        }
        Ok(msg)
    }
}

/// Splits an AVCC/HVCC buffer (4-byte big-endian NAL lengths) into NAL units.
pub fn split_length_prefixed(mut data: &[u8]) -> Option<Vec<&[u8]>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        if data.len() < 4 {
            return None;
        }
        let n = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
        data = &data[4..];
        if data.len() < n {
            return None;
        }
        out.push(&data[..n]);
        data = &data[n..];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(m: Message) {
        let b = m.encode();
        assert_eq!(Message::decode(&b).unwrap(), m);
        // every strict prefix must fail cleanly
        for i in 0..b.len() {
            assert!(Message::decode(&b[..i]).is_err());
        }
    }

    #[test]
    fn roundtrip_all() {
        rt(Message::Hello { version: 7 });
        rt(Message::ReceiverInfo(ReceiverInfo {
            model: "iMac17,1".into(),
            panel_w: 5120,
            panel_h: 2880,
            scale: 2,
            hevc_hw: true,
        }));
        rt(Message::StreamConfig(StreamConfig {
            codec: Codec::Hevc,
            fps: 60,
            width: 5120,
            height: 2880,
            scale: 2,
            tiles: vec![
                Rect {
                    x: 0,
                    y: 0,
                    w: 2560,
                    h: 2880,
                },
                Rect {
                    x: 2560,
                    y: 0,
                    w: 2560,
                    h: 2880,
                },
            ],
            bitrate_bps: 120_000_000,
        }));
        rt(Message::ParamSets {
            tile: 1,
            codec: Codec::H264,
            sets: vec![vec![0x67, 1, 2], vec![0x68, 3]],
        });
        rt(Message::Frame {
            tile: 0,
            seq: 99,
            pts_us: 123456789,
            keyframe: true,
            data: vec![0, 0, 0, 1, 0x65],
        });
        rt(Message::Input(InputEvent::MouseMove {
            x: 0.25,
            y: 0.75,
            buttons: 1,
        }));
        rt(Message::Input(InputEvent::MouseButton {
            x: 0.5,
            y: 0.5,
            button: 1,
            down: true,
            clicks: 2,
        }));
        rt(Message::Input(InputEvent::Scroll {
            dx: -1.5,
            dy: 3.0,
            precise: true,
        }));
        rt(Message::Input(InputEvent::Key {
            keycode: 53,
            down: false,
            flags: 0x100000,
        }));
        rt(Message::Input(InputEvent::Flags { flags: 0x20000 }));
        rt(Message::RequestKeyframe);
        rt(Message::Ping { t_us: 1 });
        rt(Message::Pong { t_us: 2 });
        rt(Message::Bye);
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(Message::decode(&[200]), Err(DecodeError::UnknownTag(200)));
        assert_eq!(
            Message::decode(&[tag::BYE, 0]),
            Err(DecodeError::TrailingBytes)
        );
    }

    #[test]
    fn split_nals() {
        let d = [0, 0, 0, 2, 0x67, 0x42, 0, 0, 0, 1, 0x68];
        assert_eq!(
            split_length_prefixed(&d).unwrap(),
            vec![&[0x67, 0x42][..], &[0x68][..]]
        );
        assert!(split_length_prefixed(&d[..5]).is_none());
    }
}
