# Strange attractors

GPU strange-attractor visualiser: an RK4 compute shader moves about 1M particles, which are
splatted additively into an HDR buffer that fades each frame, giving trails; an egui panel
drives it. Built on eframe 0.38 / wgpu 30. See README.md for usage and architecture.

## Commands

```sh
cargo build --release                       # binary: target/release/strange-attractors
cargo test                                  # no GPU needed (naga validates the WGSL)
ohmyrust gate --receipt                     # audit, fmt, clippy -D warnings, nextest, deny, machete
target/release/strange-attractors --screenshot out.png --attractor lorenz   # offscreen render
target/release/strange-attractors --capture out.png --frames 1200           # real window + timings
```

## Verify by looking, not by compiling

- A green build proves nothing about the picture. WGSL errors, black frames and wrong
  framing only show at runtime. After any change to rendering, run `--screenshot` and look at
  the PNG; after any change to the window path (egui, eframe, the paint callback), run
  `--capture` and look at that PNG too.
- `--screenshot` drives `GpuSim` on its own device; `--capture` covers what it does not: the
  egui paint callback, the non-sRGB swapchain encoding and the panel.
- Look at long runs too (`--frames 6000`). The look changes as the ink drop mixes, and
  fully mixed Lorenz goes soft; that is why the window re-releases the drop every 20 s.

## Invariants the compiler does not check

- `gpu::Params` must match `struct Params` in `src/shaders/attractor.wgsl` field by field.
  `params_layout_matches_the_shader` compares the offsets with naga; extend its table when
  adding a field.
- Attractor `kind` numbers and coefficient order in `attractor.rs` must match `deriv()` in
  the shader. `Attractor::derivative` is a CPU copy of `deriv()`, used only by tests; change
  both together.
- Centre, scale, `rate` and `speed_ref` per attractor were measured by integrating 4,000
  trajectories (0.5–99.5th percentile box, median speed). Re-measure rather than guess when
  adding one; `every_attractor_stays_in_frame` must pass from both start points, and
  `speed_ref_is_near_the_median_speed` must pass too.
- Brightness is normalised by particle count, pixel count and `1 - trail`, so sliders don't
  change the exposure. `MAX_TRAIL` is 0.95, because Rgba16Float cannot resolve smaller
  per-frame additions. For the same reason `scene::splat_for` never makes a splat fainter than
  `MIN_SPLAT`; it lowers `draw_share` instead, and the vertex shader skips the rest.
- The `naga` dev-dependency must be the same version as wgpu's own naga (`cargo tree -i naga`).

## Code rules (BeautifulRust lints, enforced by clippy)

- No `unwrap`, `expect` or `panic!` outside tests. `clippy.toml` exempts only `unwrap` and
  `expect` in tests, so test modules that panic carry
  `#[expect(clippy::panic, reason = "...")]`.
- No `bool` parameters (`fn_params_excessive_bools = 0`): use a two-variant enum
  (`AfterSave`, `Access`).
- Use `#[expect(lint, reason = "...")]`, never `#[allow]`; numeric casts go through narrow
  helpers (`to_f32`, `to_px`, `substeps_for`).
- Errors are `error::AppError`. Don't reintroduce `Box<dyn Error>`; the audit flags it.
- `unsafe` lives only in `macos.rs` (AppKit) and `win_console.rs` (one Win32 call), each under
  a module-level `#![expect(unsafe_code, reason = "...")]` with a `// SAFETY:` on every block.
  Miri can't run FFI, so the gate receipt stays tainted ("unverified unsafe blocks"); each
  claim was instead checked against the objc2-app-kit and windows-sys contracts by an
  independent read-only review. Repeat that review whenever these blocks change.
- `deny.toml` exceptions are documented inline: three permissive GUI-stack licenses, and no
  license check for this unpublished crate. No advisories are ignored; keep it that way.

## Portability

- Runs on Metal, Vulkan, DX12, WebGPU or desktop OpenGL 4.3. It needs compute shaders and
  storage buffers in the vertex stage; `gpu::check_support` refuses adapters without them and
  `gpu::check_limits` devices created below what the pipelines use.
- eframe requests WebGL2 limits (no storage buffers) for every GL adapter, which crashed the
  app in a VMware Windows VM. `gpu::required_limits` replaces them; the Linux container check
  is `WGPU_BACKEND=gl` under `xvfb-run` with Mesa (llvmpipe).
- Not web-ready as is (`std::fs`, `SystemTime`, `pollster`, no web entry point), and no mobile.
- eframe's default features are needed on Linux: `x11` and `wayland` are what open a window.

## Packaging and releases

- `scripts/bundle-macos.sh` (`just bundle-macos`) and `scripts/build-cross.sh`
  (`just build-cross`, Docker) write every release archive to `target/dist`.
- `packaging/macos/Info.plist` is the one source of the app's macOS identity. `build.rs` embeds
  it in the bare binary's `__TEXT,__info_plist` section, which AppKit reads for an unbundled
  binary; the bundle script copies it into the `.app`. `@VERSION@` comes from `Cargo.toml`.
- Outside an `.app`, AppKit's standard About panel shows the Finder icon of the binary's folder
  and ignores the icon eframe sets. `macos::route_about_item` points the About menu item at
  its own handler, which passes that icon explicitly. To test it with computer-use, which can't
  reach an unregistered binary: an `.app` copy without `AppIcon.icns` shows a generic icon
  through AppKit's path and the Dadras icon through ours.
- The bundle's About panel also shows `packaging/macos/Credits.html` (the repo link) and the
  copyright line from `NSHumanReadableCopyright`; `LICENSE` ships in every archive.
- winit names the About/Hide/Quit menu items after the process, not the bundle: that is why
  `macos::set_process_name` runs before the event loop.
- `assets/icon.png` (1024 px, rounded square, cut from the Dadras screenshot) is compiled in as
  the window/Dock icon and turned into the `.icns` by the bundle script.
- Check every target before trusting a lockfile: `cargo check --release --target <t>` needs no
  linker. A stale `Cargo.lock` once kept `gpu-allocator` on `windows` 0.58 while `wgpu-hal`
  used 0.62, which broke every Windows build and nothing else.
- Cross builds use their own target dir (`target/cross`): the container's build scripts are
  Linux binaries and must not mix with the host's.

## Measuring frame rate

- `--capture` prints frame-interval median/p95/max, a histogram counted in 120 Hz refreshes,
  the first hitches over 50 ms, and a validity verdict. Treat INVALID runs as no data: a
  hidden or occluded macOS window is not vsync-paced (it can show 1,000+ fps or multi-second
  stalls).
- Compare tails, not medians: a regression can be a block of slow frames that a median hides.
- Compare builds as interleaved A/B runs (ABAB) on the same machine, never against numbers
  from an earlier session. Background load and other windows over this one change the
  absolute numbers a lot.
- Measured GPU cost at 2880x1800 with no vsync: 0.8 ms (256K particles), 3.35 ms (1M),
  15.1 ms (4M).

## Startup slowness (fixed): two app bugs, exposed by eframe 0.38

Symptom: after launch, either 1000+ fps with crawling particles, or ~13 fps until the first
re-drop (cloud mode: forever). Root causes, both in this app:

1. **The initial seed could be lost.** egui-wgpu 0.38 drops a frame's encoder, including the
   paint callback's commands, when the OS gives no surface texture. That happens while the
   window is being shown. `GpuSim` recorded the reset as done when it encoded it, so a lost
   seed left every particle at the zero-initialised origin. The ~13 fps phase was 1M splats
   on one pixel. Fix: seeding gets its own `queue.submit` in `GpuSim::prepare`. Rule:
   **never assume commands encoded in `prepare` run**; anything that must happen exactly once
   is submitted directly.
2. **Aizawa has a stable equilibrium at (0, 0, -1.105)** beside its chaotic attractor.
   Particles from a cloud converge onto it and pile onto one pixel, where additive blends
   serialise, so the frame cost grew without bound (18 ms and rising at 2,400 frames).
   Fix: the shader recycles particles slower than `SETTLED_SPEED` × median speed.

eframe 0.31 didn't drop those first frames, which is why only 0.38 showed bug 1. Lessons
from finding it:
- Splats piling onto few pixels look like a GPU or compositor problem. While the app's GPU
  share was ~4%, WindowServer's was ~75%.
- `on_submitted_work_done` only fires on the next submit, so it can't measure GPU busy time.
  Use per-process GPU time from `ioreg -c AGXDeviceUserClient` (`accumulatedGPUTime`).
- Reseeding curing it pointed at particle state. Split a reset into its parts (trail clear
  vs particle seed) to find which one matters.
- `STRANGE_ATTRACTORS_DEBUG_FRAMES=1` prints `ui()` passes, frames that reached `prepare`,
  GPU completions and window state, once a second.
