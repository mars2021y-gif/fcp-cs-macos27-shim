#!/bin/bash
# FCP CS v13 macOS 27 compatibility shim — installer
# Requires: cargo (Rust toolchain), python3 with lief

set -e

APP="${FCP_APP:-/Applications/Final Cut Pro Creator Studio.app}"

if [ ! -d "$APP" ]; then
  echo "ERROR: Final Cut Pro CS not found at: $APP"
  echo "Set FCP_APP=/path/to/your/bundle.app if it's installed elsewhere."
  exit 1
fi

echo "==> Checking toolchain"
command -v cargo >/dev/null || { echo "cargo not found. Install Rust: https://rustup.rs"; exit 1; }
command -v codesign >/dev/null || { echo "codesign not found. Install Xcode Command Line Tools: xcode-select --install"; exit 1; }
python3 -c "import lief" 2>/dev/null || { echo "Installing lief..."; pip3 install --user lief; }

echo "==> Building dylib"
cd fcp-patch
cargo build --release --target aarch64-apple-darwin
DYLIB=target/aarch64-apple-darwin/release/libfcp_patch.dylib
codesign --force --sign - "$DYLIB"

echo "==> Embedding into bundle"
cp "$DYLIB" "$APP/Contents/Frameworks/libfcp_patch.dylib"

python3 - <<PY
import lief
app = "$APP/Contents/MacOS/Final Cut Pro"
fat = lief.MachO.parse(app)
target = "@executable_path/../Frameworks/libfcp_patch.dylib"
for binary in fat:
    # skip if already embedded
    already = any(c.name == target for c in binary.libraries)
    if already:
        print(f"  (slice {binary.header.cpu_type.name}: already has {target})")
        continue
    cmd = lief.MachO.DylibCommand.load_dylib(target)
    binary.add(cmd)
    print(f"  added LC_LOAD_DYLIB to slice {binary.header.cpu_type.name}")
fat.write(app)
PY

echo "==> Re-signing bundle"
cd ..
codesign --force --deep --sign - --entitlements entitlements.plist "$APP"

echo "==> Verifying"
codesign --verify --deep "$APP" && echo "    signature OK"

echo ""
echo "Done. Launch Final Cut Pro normally (Launchpad, Finder, or:"
echo "  open \"$APP\")."
echo "First launch takes 50-70 seconds."
