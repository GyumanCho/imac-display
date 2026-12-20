use common::models::{CodecPref, Prefs};

pub const USAGE: &str = "usage: idisplay-sender <receiver-ip>[:port] [--fps N] [--codec auto|h264|hevc] [--bitrate-mbps N]

  Run idisplay-receiver on the iMac first. Over a Thunderbolt cable the iMac's
  address is shown on its screen (169.254.x.x on the Thunderbolt Bridge).";

#[derive(Debug, Clone)]
pub struct Args {
    pub addr: String,
    pub prefs: Prefs,
}

pub fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut addr = None;
    let mut prefs = Prefs::default();
    while let Some(a) = it.next() {
        let mut val = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--fps" => prefs.fps = val("--fps")?.parse().map_err(|_| "bad --fps")?,
            "--bitrate-mbps" => {
                let m: u64 = val("--bitrate-mbps")?
                    .parse()
                    .map_err(|_| "bad --bitrate-mbps")?;
                prefs.bitrate_bps = Some(m * 1_000_000);
            }
            "--codec" => {
                prefs.codec = match val("--codec")?.as_str() {
                    "auto" => CodecPref::Auto,
                    "h264" => CodecPref::H264,
                    "hevc" => CodecPref::Hevc,
                    c => return Err(format!("unknown codec {c}")),
                }
            }
            "-h" | "--help" => return Err("help".into()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => addr = Some(s.to_string()),
        }
    }
    let mut addr = addr.ok_or("missing receiver address")?;
    if !addr.contains(':') {
        addr = format!("{addr}:{}", common::DEFAULT_PORT);
    }
    Ok(Args { addr, prefs })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> Result<Args, String> {
        parse(s.split_whitespace().map(String::from))
    }
    #[test]
    fn parses() {
        let a = p("169.254.1.2 --fps 30 --codec hevc --bitrate-mbps 80").unwrap();
        assert_eq!(a.addr, "169.254.1.2:47800");
        assert_eq!(a.prefs.fps, 30);
        assert_eq!(a.prefs.codec, CodecPref::Hevc);
        assert_eq!(a.prefs.bitrate_bps, Some(80_000_000));
        assert_eq!(p("10.0.0.2:9000").unwrap().addr, "10.0.0.2:9000");
        assert!(p("--fps 30").is_err());
    }
}
