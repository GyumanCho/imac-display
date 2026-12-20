#!/bin/sh
# Builds both apps on a Mac (Apple Silicon or Intel) into ./dist.
#   sender   : MacBook, native arch, macOS 13+
#   receiver : iMac late 2012 – late 2015, x86_64, macOS 10.15+
set -eu
cd "$(dirname "$0")/.."
rustup target add x86_64-apple-darwin >/dev/null

MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --release -p idisplay-sender
MACOSX_DEPLOYMENT_TARGET=10.15 cargo build --release -p idisplay-receiver --target x86_64-apple-darwin

rm -rf dist && mkdir -p dist
bundle() { # name exe plist
  app="dist/$1.app"
  mkdir -p "$app/Contents/MacOS"
  cp "$2" "$app/Contents/MacOS/"
  cp "$3" "$app/Contents/Info.plist"
  codesign --force --sign - "$app"   # ad-hoc signature, personal use
}
bundle "iDisplay Receiver" target/x86_64-apple-darwin/release/idisplay-receiver packaging/Receiver-Info.plist
cp target/release/idisplay-sender dist/
codesign --force --sign - dist/idisplay-sender

lipo -info "dist/iDisplay Receiver.app/Contents/MacOS/idisplay-receiver"
otool -l "dist/iDisplay Receiver.app/Contents/MacOS/idisplay-receiver" | grep -A3 -E "LC_BUILD_VERSION|LC_VERSION_MIN" | grep -E "minos|version" | head -2
echo "Done: dist/idisplay-sender (MacBook), dist/iDisplay Receiver.app (copy to the iMac)"
