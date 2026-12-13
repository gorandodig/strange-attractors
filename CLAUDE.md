# Strange attractors

GPU strange-attractor visualiser: an RK4 compute shader moves about 1M particles, which are
splatted additively into an HDR buffer that fades each frame, giving trails; an egui panel
drives it. Built on eframe 0.38 / wgpu 30. See README.md for usage and architecture.

## Commands

```sh
cargo build --release                       # binary: target/release/strange-attractors
cargo test                                  # 18 tests, no GPU needed (naga validates the WGSL)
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
  adding one; `every_attractor_stays_in_frame` must pass from both start points.
- Brightness is normalised by particle count, pixel count and `1 - trail`, so sliders don't
  change the exposure. `MAX_TRAIL` is 0.95, because Rgba16Float cannot resolve smaller
  per-frame additions.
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
- `deny.toml` exceptions are documented inline: three permissive GUI-stack licenses, and no
  license check for this unpublished crate. No advisories are ignored; keep it that way.

## Portability

- Runs on Metal, Vulkan, DX12 or WebGPU. It needs compute shaders and storage buffers in the
  vertex stage, so GL/GLES/WebGL2 adapters are refused at startup (`gpu::check_support`).
- Not web-ready as is (`std::fs`, `SystemTime`, `pollster`, no web entry point), and no mobile.
- eframe's default features are needed on Linux: `x11` and `wayland` are what open a window.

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

## eframe 0.38 slow start on macOS

Established (2026-12-13, macOS, 120 Hz displays):
- Same app code, interleaved A/B: eframe 0.31 / wgpu 24 had 0 frames over 50 ms; 0.38 /
  wgpu 30 had about 287 per run. All of them fell in roughly the first 25 s after launch, at
  about 15 fps, then it ran at a steady 120 fps.
- During that phase the time is spent in `get_current_texture`: macOS hands out drawables at
  about 15 Hz. This app's own cost is under 1 ms CPU and 3.35 ms GPU per frame.
- Ruled out: eframe's `ControlFlow` change (patched back to Poll, no change); present mode and
  frame latency (still slow with vsync off); the `system_fonts` feature; surface alpha mode
  (`Auto` in both); surface reconfiguration (configure only runs at window creation, and
  `present_with_transaction` stays false).

Not established: which release introduced it. A minimal eframe window (no GPU load) was
built against every release from 0.31.1 to 0.38.0. All of them, 0.31 included, moved
together between ~119 and ~65 fps as WindowServer load changed. Without GPU load the probe
can't tell versions apart. To finish the bisect, give the probe a paint callback with
about 3 ms of GPU work per frame, and run it while WindowServer is quiet. Measure GPU use per
process from `ioreg -c AGXDeviceUserClient` (`accumulatedGPUTime`).

In eframe 0.32 and 0.33, `default-features = false` drops wgpu's native backends. Those builds
then panic at startup ("No wgpu backend feature ... was enabled"). Add a direct `egui-wgpu`
dependency with default features.

## Working in this environment (Claude Code)

- The sandbox blocks writes to `~/.cargo` and has no GPU: run `cargo` with network/registry
  access, and any `--screenshot` or `--capture`, outside the sandbox. Opening the window
  shows it on the user's screen.
- The toolchain is MacPorts Rust (no rustup), with only the `aarch64-apple-darwin` standard
  library installed, so other targets can't be cross-checked locally. `sed` on PATH is GNU sed.
- Use absolute paths, never `$TMPDIR`, in any command that deletes files; `$TMPDIR` differs
  between sandboxed and unsandboxed shells.
