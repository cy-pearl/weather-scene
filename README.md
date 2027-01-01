# Weather Scene

Lightweight native macOS desktop weather overlay (**Snow** + **Optical Window-Cling Rain**) powered by a shared Rust physics engine and native Metal rendering.

## Features

- **Snow & Optical Window-Cling Rain**: Multi-depth snowfall with rounded-corner window/Dock drifts, drag/shake shedding, close/minimize chunk drops, plus optical window-clinging rain with continuous lubricated wet capillary tracks and hanging bezel drops.
- **4-Tier Meteorological Presets**: Light / Moderate / Heavy / Storm (`小 / 中 / 大 / 暴`) scaling particle density, size, speed, and gust turbulence.
- **Free Wind Direction**: Calm (`↓`), Left (`←`), Right (`→`), Random Swirl (`⟳`), or custom bidirectional slider (`-100%..+100%`).
- **Screenshot & Screen-Share Hiding**: Excludes the overlay from screenshots via `NSWindow.sharingType = .none` by default.
- **Low Overhead**: Pauses on screen sleep/lock and throttles frame rate in Low Power Mode.

## Project Structure

- `crates/frostveil-core`: Platform-agnostic Rust physics engine (`cargo test --workspace`).
- `crates/frostveil-ffi`: C-ABI static library (`libfrostveil_ffi.a`) and C99 header (`include/frostveil.h`).
- `macos/`: Native macOS menu-bar application (`Weather Scene.app`, Swift + AppKit + Metal) + Universal `.dmg` packager.
- `web-demo/`: Standalone browser desktop simulator mirroring the Rust physics engine.
- `ARCHITECTURE.md`: Full technical design and roadmap.

## Build macOS `.app` and `.dmg` (on macOS 13+ with Xcode & Rust)

```bash
cd macos
# Fast native build (.app + .dmg)
./build.sh --dmg

# Universal Apple Silicon + Intel build (.app + .dmg)
rustup target add aarch64-apple-darwin x86_64-apple-darwin
./build.sh --universal --dmg
```

> **First Launch Note (Ad-hoc Signed Build)**: Because local and CI builds are ad-hoc signed without a paid Apple Developer ID certificate, macOS Gatekeeper may warn on first open. Right-click `Weather Scene.app` → **Open** (or run `xattr -cr "/Applications/Weather Scene.app"`) once to launch it.
