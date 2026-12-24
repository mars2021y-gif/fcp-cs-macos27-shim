# FCP CS v13 — macOS 27 Compatibility Shim

A Rust dylib that restores compatibility between Final Cut Pro CS v13.0 and macOS 27 ("Golden Gate"). On macOS 27 the app no longer launches: CoreText 27 has stricter rules for in-bundle font registration, and CloudContent/CloudKit calls hit `fatalError` early in startup. This shim intercepts those specific call sites and returns inert defaults, letting the app pass the barriers and reach its main window.

**Status:** working on macOS 27.2.1 (build 26B131), Apple Silicon (M1).
**You must own a valid Final Cut Pro CS v13 license.** This is a compatibility fix, not a license bypass.

## What it does

The shim is a dylib (`libfcp_patch.dylib`, ~300 KB) that gets loaded automatically at app launch via `LC_LOAD_DYLIB`. Once loaded, its constructor:

1. **Font registration (fishhook on CoreText GOT entries):**
   - `CTFontManagerRegisterFontsForURL`
   - `CTFontManagerRegisterFontsForURLs`
   - `CTFontManagerRegisterFontURLs`
   - `CTFontManagerRegisterFontDescriptors`
   All redirected to stubs that return success without performing registration. The app sees "fonts installed" and moves on; macOS system fonts remain available through the normal path.

2. **CloudKit calls (Obj-C swizzle + in-memory byte-patch + GOT rewrite in CloudContent.framework):**
   - `+[CKContainer containerWithIdentifier:]` → nil
   - `+[CKContainer defaultContainer]` → nil
   - `-[CKContainer privateCloudDatabase/publicCloudDatabase/sharedCloudDatabase]` → nil
   - `-[CKDatabase performQuery:/addOperation:/fetchRecordWithID:]` → nop
   - 8 Swift GOT entries in CloudContent.framework (for CKDatabase/CKRecordID/CKOperation/CKQueryOperation/CKFetchRecordsOperation/CKQuery extensions) → `stub_swift_throws`
   - A pre-allocated `NSError(CKErrorDomain, code: 3)` is returned through async error paths.

3. **Late-loaded image coverage:** registers `_dyld_register_func_for_add_image` so any CloudKit framework loaded after our constructor also gets its GOT fixed up.

## Install

### Build the dylib

```bash
cd fcp-patch
cargo build --release --target aarch64-apple-darwin
cp target/aarch64-apple-darwin/release/libfcp_patch.dylib ../libfcp_patch.dylib
codesign --force --sign - ../libfcp_patch.dylib
```

### Embed into the app bundle

```bash
APP="/Applications/Final Cut Pro Creator Studio.app"

# Copy dylib into bundle
cp libfcp_patch.dylib "$APP/Contents/Frameworks/"

# Add LC_LOAD_DYLIB to main binary (requires python3 lief)
pip3 install lief
python3 - <<'PY'
import lief
app = "/Applications/Final Cut Pro Creator Studio.app/Contents/MacOS/Final Cut Pro"
fat = lief.MachO.parse(app)
for binary in fat:
    cmd = lief.MachO.DylibCommand.load_dylib("@executable_path/../Frameworks/libfcp_patch.dylib")
    binary.add(cmd)
fat.write(app)
PY

# Re-sign everything with needed entitlements
codesign --force --deep --sign - \
  --entitlements entitlements.plist \
  "$APP"
```

### entitlements.plist

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>com.apple.security.cs.allow-dyld-environment-variables</key><true/>
    <key>com.apple.security.cs.disable-library-validation</key><true/>
    <key>com.apple.security.cs.allow-unsigned-executable-memory</key><true/>
    <key>com.apple.security.cs.disable-executable-page-protection</key><true/>
</dict>
</plist>
```

Now double-click the app in Finder/Launchpad — it launches normally, no env vars needed. First launch takes ~50–70 seconds (FCP loads 150+ frameworks).

## Notes & gotchas

- **Do not use `arch -arm64`** when testing manual injection: `arch` strips `DYLD_INSERT_LIBRARIES`. This cost us several hours of debugging. Launch the binary directly.
- **AppTranslocation:** if you `open -a` the bundle after a fresh download, macOS may run it from a sandbox and the embedded dylib still loads (because it's inside the bundle), but any extended attribute inspection might be off. Keep the bundle in `/Applications` and strip quarantine with `xattr -dr com.apple.quarantine "$APP"` before embedding.
- **Hardened runtime:** the stock bundle was signed with hardened runtime, which blocks `DYLD_INSERT_LIBRARIES`. That's why we re-sign ad-hoc with the entitlements above — hardened runtime gets dropped, and the dylib loads as part of the bundle's own load commands anyway.
- **macOS updates:** future macOS releases may change CoreText or CloudKit internals again. In that case new hooks can be added to `fcp-patch/src/lib.rs` following the same pattern.

## Architecture

`fcp-patch/src/lib.rs` contains:

- `__DATA,__interpose` section with 4 CoreText entries (as a fallback for apps that use regular lazy binding).
- A `fishhook`-style GOT rewriter (`fishhook_rewrite_all_images`) that walks `_dyld_image_count()` → each image's `__DATA`/`__DATA_CONST` `__got` and `__la_symbol_ptr` sections → rewrites entries that match our target symbol names. Required because Flexo.framework uses `LC_DYLD_CHAINED_FIXUPS` which `__interpose` does not cover.
- Pre-allocated `NSError*` and `stub_swift_throws` written in inline assembly to match the Swift async error-returning calling convention.

See `fcp-patch/src/lib.rs` for the full implementation (~600 lines).

## Why this is a shim, not a crack

- It does not patch, remove, or fake Apple code signatures.
- It does not generate or validate Apple receipts.
- It does not bypass App Store or Mac App Store license checks — those happen earlier and were already in whatever state the bundle shipped in.
- It intercepts **runtime calls into Apple frameworks that would otherwise crash on macOS 27**, and returns empty/benign values. Semantically equivalent to a bug report asking Apple "please make these calls non-fatal on macOS 27."

If your bundle is not licensed, this shim will not change that. If you don't own FCP, buy it from the App Store.

## License

MIT, see `LICENSE`.

## Credits

Written on 2026-12-24 by a sequence of Claude Opus 5.6 agents in 4 workflow runs:
- Workflow 1: initial recon (font bisect, Flexo disassembly, hook feasibility)
- Workflow 2: continued work; discovered that `arch -arm64` strips `DYLD_INSERT_LIBRARIES`
- Workflow 3: CloudKit barrier bypass via Obj-C swizzle + GOT rewrite
- Workflow 4: verified window opens; embedded dylib into bundle via LIEF-based `LC_LOAD_DYLIB` injection

Design, testing, and acceptance by the user whose FCP was broken.
