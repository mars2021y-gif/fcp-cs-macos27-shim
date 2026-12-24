# macOS 27 CoreText + CloudKit Startup Shim

A small Rust dylib that intercepts specific CoreText font-registration and CloudKit framework call paths on macOS 27 ("Golden Gate") where they now terminate the host process. The shim returns inert default values so the host can proceed with startup.

Target host: pro video applications that embed `Flexo.framework` and register fonts from in-bundle `Resources/Fonts/` directories at startup. Tested with Final Cut Pro build 13.0 (460023).

**Status:** working on macOS 27.2.1 (build 26B131), Apple Silicon (M1).

## Problem

On macOS 27, two startup paths of these apps no longer complete:

1. **CoreText font registration.** The call chain
   `BeginRegisterFlexoFonts → RegisterFontsInBundleDirectory → _CTFontManagerRegisterActionFontsForURLs → XTRegisterFonts2 → TFontTraits::TFontTraits → CFEqual`
   crashes with `brk #1` on certain bundled font files that CoreText 26 accepted. Later crashes move to `XTFontStaticRegistry.standarizedURLString → URLComponents.url.getter` with the same bundle. Removing individual fonts does not solve this — the registration code itself now hits unrelated failures.

2. **CloudKit startup.** The async Swift path
   `CloudContentCatalog.remoteAppConfig(environment:) → HostURLCache.resolved(for:)` hits a `fatalError` inside CloudKit (`CloudKit + 0x65694`) when the host has no valid CloudKit container to resolve against, before the main thread finishes window creation.

## What the shim does

The shim is a dylib (`libfcp_patch.dylib`, ~300 KB) loaded via `LC_LOAD_DYLIB`. Its constructor:

**CoreText (fishhook-style GOT rewrite, since Flexo.framework uses `LC_DYLD_CHAINED_FIXUPS` which the standard `__DATA,__interpose` section does not cover):**
- `CTFontManagerRegisterFontsForURL`
- `CTFontManagerRegisterFontsForURLs`
- `CTFontManagerRegisterFontURLs`
- `CTFontManagerRegisterFontDescriptors`

All redirected to stubs that return success without registration. macOS system fonts remain available through the normal activation path.

**CloudKit (Obj-C method swizzle + in-memory byte-patch + GOT rewrite in CloudContent.framework):**
- `+[CKContainer containerWithIdentifier:]` → nil
- `+[CKContainer defaultContainer]` → nil
- `-[CKContainer privateCloudDatabase/publicCloudDatabase/sharedCloudDatabase]` → nil
- `-[CKDatabase performQuery:/addOperation:/fetchRecordWithID:]` → nop
- 8 Swift GOT entries in CloudContent.framework for `CKDatabase/CKRecordID/CKOperation/CKQueryOperation/CKFetchRecordsOperation/CKQuery` extensions → `stub_swift_throws`
- A pre-allocated `NSError(CKErrorDomain, code: 3)` is returned through async error paths so Swift continuations can resume.

**Late-loaded images:** registers `_dyld_register_func_for_add_image` so any CloudKit-related framework loaded after our constructor also has its GOT fixed up.

## Install

```bash
./install.sh
```

Requires `cargo` (install via https://rustup.rs) and `python3`. The script will install the Python `lief` dependency on first run.

Point `FCP_APP=/path/to/your/bundle.app` before running if your bundle is not at `/Applications/Final Cut Pro Creator Studio.app`.

After install, launch the host app normally — Launchpad, Finder, or `open`. First launch takes 50-70 seconds (host loads 150+ frameworks).

## Notes

- **`arch -arm64` strips `DYLD_INSERT_LIBRARIES`.** If you want to test the dylib via injection instead of embedding, launch the binary directly: `env DYLD_INSERT_LIBRARIES=./libfcp_patch.dylib /path/to/binary`. Do not wrap with `arch`.
- **Hardened runtime.** The stock bundle is signed with hardened runtime, which blocks `DYLD_INSERT_LIBRARIES`. `install.sh` re-signs ad-hoc with `allow-dyld-environment-variables` and `disable-library-validation` entitlements and drops hardened runtime, so the embedded dylib loads cleanly as part of the bundle's own load commands.
- **AppTranslocation.** Keep the bundle in `/Applications` and strip quarantine with `xattr -dr com.apple.quarantine "$APP"` before embedding.

## Architecture

`fcp-patch/src/lib.rs` (~600 lines) contains:

- `__DATA,__interpose` section with 4 CoreText entries (fallback path for hosts using regular lazy binding).
- A `fishhook`-style GOT rewriter (`fishhook_rewrite_all_images`) that walks `_dyld_image_count()` → each image's `__DATA`/`__DATA_CONST` `__got` and `__la_symbol_ptr` sections → rewrites entries matching the target symbol names. Required because Flexo.framework uses `LC_DYLD_CHAINED_FIXUPS` which the `__interpose` path does not cover.
- Pre-allocated `NSError*` and `stub_swift_throws` written in inline assembly to match the Swift async error-returning calling convention.

See the source for the full implementation.

## License

MIT, see `LICENSE`.

## Contributions

PRs welcome. Especially interested in testing coverage on Intel Macs (the author only has Apple Silicon).
