//! MacBook side: creates a virtual display, captures it, encodes it and
//! streams it to the iMac receiver. Injects the iMac's keyboard/mouse input.
//!
//! Usage: idisplay-sender <receiver-ip>[:port] [--fps 60] [--codec auto|h264|hevc]
//!                        [--bitrate-mbps N]

mod args;
#[cfg(target_os = "macos")]
mod mac;

fn main() {
    let args = match args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{}", args::USAGE);
            std::process::exit(2);
        }
    };
    #[cfg(target_os = "macos")]
    {
        if let Err(e) = mac::run(args) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = args;
        eprintln!("idisplay-sender only runs on macOS 13 or later.");
        std::process::exit(1);
    }
}
