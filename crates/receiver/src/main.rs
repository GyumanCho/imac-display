//! iMac side: full-screen receiver. Decodes the MacBook's extended display
//! and sends this iMac's keyboard and mouse back.
//!
//! Usage: idisplay-receiver [--port 47800]
//! Quit: Control+Option+Command+Q

#[cfg(target_os = "macos")]
mod mac;

fn main() {
    let mut port = common::DEFAULT_PORT;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => port = it.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            _ => {
                eprintln!("usage: idisplay-receiver [--port N]");
                std::process::exit(2);
            }
        }
    }
    #[cfg(target_os = "macos")]
    mac::run(port);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = port;
        eprintln!("idisplay-receiver only runs on macOS 10.15 or later.");
        std::process::exit(1);
    }
}
