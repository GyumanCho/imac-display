//! iMac models released late 2012 – late 2015 (Apple released no 2016 iMac)
//! and the logic that turns a receiver's capabilities into a [`StreamConfig`].

use crate::proto::{Codec, ReceiverInfo, Rect, StreamConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImacModel {
    pub id: &'static str,
    pub name: &'static str,
    pub panel_w: u32,
    pub panel_h: u32,
    /// Retina panels run at 2x.
    pub scale: u32,
    /// Last macOS release Apple supports on this model.
    pub max_macos: &'static str,
    /// Intel generation has a hardware HEVC decoder (Skylake+).
    pub hevc_capable: bool,
}

const fn m(
    id: &'static str,
    name: &'static str,
    panel_w: u32,
    panel_h: u32,
    scale: u32,
    max_macos: &'static str,
    hevc_capable: bool,
) -> ImacModel {
    ImacModel {
        id,
        name,
        panel_w,
        panel_h,
        scale,
        max_macos,
        hevc_capable,
    }
}

pub const IMAC_MODELS: &[ImacModel] = &[
    m(
        "iMac13,1",
        "iMac 21.5\" Late 2012",
        1920,
        1080,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac13,2",
        "iMac 27\" Late 2012",
        2560,
        1440,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac13,3",
        "iMac 21.5\" Early 2013",
        1920,
        1080,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac14,1",
        "iMac 21.5\" Late 2013",
        1920,
        1080,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac14,2",
        "iMac 27\" Late 2013",
        2560,
        1440,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac14,3",
        "iMac 21.5\" Late 2013",
        1920,
        1080,
        1,
        "10.15",
        false,
    ),
    m(
        "iMac14,4",
        "iMac 21.5\" Mid 2014",
        1920,
        1080,
        1,
        "11",
        false,
    ),
    m(
        "iMac15,1",
        "iMac Retina 5K 27\" Late 2014 / Mid 2015",
        5120,
        2880,
        2,
        "11",
        false,
    ),
    m(
        "iMac16,1",
        "iMac 21.5\" Late 2015",
        1920,
        1080,
        1,
        "12",
        false,
    ),
    m(
        "iMac16,2",
        "iMac Retina 4K 21.5\" Late 2015",
        4096,
        2304,
        2,
        "12",
        false,
    ),
    m(
        "iMac17,1",
        "iMac Retina 5K 27\" Late 2015",
        5120,
        2880,
        2,
        "12",
        true,
    ),
];

pub fn lookup(model_id: &str) -> Option<&'static ImacModel> {
    IMAC_MODELS.iter().find(|m| m.id == model_id)
}

/// Largest frame H.264 Level 5.2 allows (36 864 macroblocks = 4096x2304).
pub const H264_MAX_FRAME_PIXELS: u64 = 36_864 * 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecPref {
    Auto,
    H264,
    Hevc,
}

#[derive(Debug, Clone, Copy)]
pub struct Prefs {
    pub fps: u32,
    pub codec: CodecPref,
    /// `None` = derive from resolution and fps.
    pub bitrate_bps: Option<u64>,
    /// Frames larger than this are split into vertical stripes.
    pub max_tile_pixels: u64,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            fps: 60,
            codec: CodecPref::Auto,
            bitrate_bps: None,
            max_tile_pixels: H264_MAX_FRAME_PIXELS,
        }
    }
}

/// Splits `w x h` into the fewest equal vertical stripes that each fit
/// `max_pixels`, with widths kept on 16-pixel (macroblock) boundaries.
pub fn tile_layout(w: u32, h: u32, max_pixels: u64) -> Vec<Rect> {
    let mut n = 1u32;
    loop {
        let tw = (w / n) & !15;
        if (tw as u64) * (h as u64) <= max_pixels || tw <= 16 {
            break;
        }
        n += 1;
    }
    let base = (w / n) & !15;
    (0..n)
        .map(|i| {
            let x = i * base;
            let tw = if i + 1 == n { w - x } else { base };
            Rect { x, y: 0, w: tw, h }
        })
        .collect()
}

/// Decides codec, tiling, fps and bitrate for a receiver.
pub fn plan_stream(info: &ReceiverInfo, prefs: &Prefs) -> StreamConfig {
    let model = lookup(&info.model);
    let (w, h, scale) = match model {
        Some(m) => (m.panel_w, m.panel_h, m.scale),
        None => (info.panel_w, info.panel_h, info.scale.clamp(1, 2)),
    };
    let hevc_ok = info.hevc_hw && model.is_none_or(|m| m.hevc_capable);
    let codec = match prefs.codec {
        CodecPref::Hevc if hevc_ok => Codec::Hevc,
        // H.264 has the lowest encode/decode latency on every model.
        _ => Codec::H264,
    };
    let fps = prefs.fps.clamp(15, 60);
    let tiles = tile_layout(w, h, prefs.max_tile_pixels);
    let bitrate_bps = prefs.bitrate_bps.unwrap_or_else(|| {
        // ~0.1 bit per pixel per frame works well for desktop content.
        let b = (w as u64 * h as u64 * fps as u64) / 10;
        let b = if codec == Codec::Hevc { b * 7 / 10 } else { b };
        b.clamp(20_000_000, 200_000_000)
    });
    StreamConfig {
        codec,
        fps,
        width: w,
        height: h,
        scale,
        tiles,
        bitrate_bps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(model: &str, hevc: bool) -> ReceiverInfo {
        ReceiverInfo {
            model: model.into(),
            panel_w: 0,
            panel_h: 0,
            scale: 1,
            hevc_hw: hevc,
        }
    }

    #[test]
    fn every_model_plans_within_h264_limits() {
        for m in IMAC_MODELS {
            let c = plan_stream(&info(m.id, m.hevc_capable), &Prefs::default());
            assert_eq!((c.width, c.height), (m.panel_w, m.panel_h), "{}", m.id);
            assert_eq!(c.tiles.iter().map(|t| t.w).sum::<u32>(), c.width);
            for t in &c.tiles {
                assert!(
                    (t.w as u64 * t.h as u64) <= H264_MAX_FRAME_PIXELS,
                    "{} {:?}",
                    m.id,
                    t
                );
                assert_eq!(t.x % 16, 0);
            }
            assert_eq!(c.codec, Codec::H264, "auto must pick H.264");
        }
    }

    #[test]
    fn five_k_is_two_tiles() {
        let c = plan_stream(&info("iMac15,1", false), &Prefs::default());
        assert_eq!(
            c.tiles,
            vec![
                Rect {
                    x: 0,
                    y: 0,
                    w: 2560,
                    h: 2880
                },
                Rect {
                    x: 2560,
                    y: 0,
                    w: 2560,
                    h: 2880
                }
            ]
        );
        assert_eq!(c.scale, 2);
    }

    #[test]
    fn four_k_and_1440p_single_tile() {
        assert_eq!(
            plan_stream(&info("iMac16,2", false), &Prefs::default())
                .tiles
                .len(),
            1
        );
        assert_eq!(
            plan_stream(&info("iMac13,2", false), &Prefs::default())
                .tiles
                .len(),
            1
        );
    }

    #[test]
    fn hevc_only_on_late_2015_27() {
        let p = Prefs {
            codec: CodecPref::Hevc,
            ..Prefs::default()
        };
        assert_eq!(plan_stream(&info("iMac17,1", true), &p).codec, Codec::Hevc);
        assert_eq!(plan_stream(&info("iMac17,1", false), &p).codec, Codec::H264);
        assert_eq!(plan_stream(&info("iMac15,1", true), &p).codec, Codec::H264);
    }

    #[test]
    fn unknown_model_uses_reported_panel() {
        let i = ReceiverInfo {
            model: "Mac-x".into(),
            panel_w: 2560,
            panel_h: 1440,
            scale: 1,
            hevc_hw: false,
        };
        let c = plan_stream(&i, &Prefs::default());
        assert_eq!((c.width, c.height, c.tiles.len()), (2560, 1440, 1));
    }
}
