# Strange attractors

About a million particles integrated with RK4 in a wgpu compute shader. They are drawn
additively into an HDR buffer that fades a little each frame, which leaves glowing trails. The
window is egui on wgpu, with live controls in a floating panel.

![The default launch: Aizawa, ink-drop mode](screenshots/window.png)

Six attractors are built in: Lorenz, Aizawa, Thomas, Halvorsen, Dadras and Rössler
(`screenshots/` has one PNG of each). By default every particle starts as a single tiny
**ink drop**; sensitive dependence on initial conditions stretches and folds it into filaments
across the attractor. In the window the drop is released again every 20 s
(the **Re-drop** slider; 0 turns it off), because a fully mixed attractor is less striking than one
being spread. **Scatter** starts the particles as a cloud that collapses onto the attractor instead.

## Run

```sh
cargo run --release
cargo run --release -- --attractor lorenz --palette ember --particles 2097152
```

| Input | Action |
|---|---|
| drag / scroll or pinch | orbit / zoom |
| `1`-`6` | choose the attractor |
| `D` / `C` | ink drop / scatter cloud |
| `Space`, `A`, `P` | pause, auto-rotate, next palette |
| `S` | save the window as `attractor-<time>.png` |
| `H` | hide the panel |

### Images without the UI

```sh
# Offscreen: no window, simulate 600 frames at 1/60 s, save the final frame
cargo run --release -- --screenshot out.png --attractor thomas --size 1600x1000

# The real window, saved after N frames, then closed
cargo run --release -- --capture window.png --frames 600
```

`--capture` also prints frame timings for the run, so it doubles as a benchmark:
- the frame interval, plus the CPU time in `ui()` and for the whole frame, as median, p95 and max;
- a histogram of intervals counted in 120 Hz refreshes;
- the first frames slower than 50 ms;
- a verdict. A run is marked invalid when the window wasn't on screen, because macOS doesn't
  vsync-pace a hidden window.

`STRANGE_ATTRACTORS_DEBUG_FRAMES=1` prints, once a second, the `ui()` passes, the frames that
reached the GPU callback, GPU completions, and the window state egui sees.

## How it works

| File | Role |
|---|---|
| `src/shaders/attractor.wgsl` | All GPU code: seed and RK4 compute passes, point splats, trail fade, tonemap |
| `src/gpu.rs` | `GpuSim`: buffers, HDR target, five pipelines; knows nothing about egui |
| `src/scene.rs` | Turns `Settings` and the camera into one frame's uniforms (shared by window and PNG) |
| `src/attractor.rs` | Equations, coefficients and measured framing constants |
| `src/app.rs` | eframe app; drives `GpuSim` from an `egui_wgpu` paint callback |
| `src/headless.rs` | `--screenshot`: the same `GpuSim` on its own wgpu device |

Each frame:
1. `simulate` advances every particle by `rate × speed × dt` of simulated time, in 4 or more
   RK4 substeps, and stores its speed for colouring.
2. A fullscreen pass multiplies the `Rgba16Float` history by the trail factor, using the blend
   constant.
3. Particles are drawn as additive points. Colour is a cosine palette indexed by
   `speed / (speed + median speed)`. Brightness is normalised for particle count, resolution
   and trail length, so changing those sliders does not change the exposure.
4. `composite_fs` tonemaps (`1 - exp(-x)`), adds a soft glow and vignette, and dithers in gamma
   space.

Each attractor's centre, scale and median speed were measured by integrating 4,000
trajectories. A unit test checks those constants against a CPU copy of the shader's equations.

## Checks

`cargo test` runs 19 tests. They parse and validate the WGSL with naga and check the Rust
`Params` struct field by field against the shader's uniform layout. They also integrate every
attractor to check it stays bounded, and cover the camera, palettes, settings maths and CLI.

The project was scaffolded with `ohmyrust new egui` and uses its strict lints: no
`unwrap`/`expect`/`panic` outside tests, no `unsafe`, and reasons on every lint expectation.
Errors are a concrete `AppError` enum; no audit rule is waived.
`ohmyrust gate` passes every step: audit, fmt, clippy (`-D warnings`), nextest, `cargo deny`
and `cargo machete`. Its receipt is untainted.
`deny.toml` makes two exceptions, both documented inline: it allows three permissive licenses
used by the GUI stack (BSL-1.0, OFL-1.1, Ubuntu-font-1.0), and it skips the license check for
this unpublished crate. No security advisories are ignored. `cargo audit` reports none, and
lists only unmaintained-crate warnings deep in egui's dependencies.

Built on eframe 0.38 / egui 0.38 / wgpu 30, which needs Rust 1.95 or newer.

## Where it runs

Verified only on macOS 27 on an Apple M5 Pro (Metal). The rest below is reasoning from the
dependency tree and the shader's requirements, not a tested build.

| Platform | Status | Notes |
|---|---|---|
| macOS (Apple Silicon, Intel) | Runs | Metal. Tested on Apple Silicon only; the oldest supported macOS version is not checked. |
| Windows 10/11 (x64, ARM64) | Should run | DX12 or Vulkan. A console window opens alongside the app, because there is no `windows_subsystem` attribute. |
| Linux (x86-64, ARM64), X11 or Wayland | Should run | Vulkan driver needed (Mesa RADV/ANV, NVIDIA). |
| Browser | Not as-is | The renderer would work on WebGPU, but the app uses `std::fs`, `SystemTime` and `pollster`, and has no web entry point. WebGL2 can't run it. |
| iOS / Android | No | No mobile entry point; eframe doesn't target iOS. |

The GPU must support **compute shaders and storage buffers in the vertex stage**: Vulkan, Metal
or DX12 class hardware from roughly 2015 on. OpenGL / GLES-only adapters fail; that includes
old GPUs, many VMs without GPU passthrough, and the Raspberry Pi's GL driver. The app checks
this at startup and says so, rather than panicking. Default limits cover 4M particles (a
64 MB storage buffer), and the HDR target is capped at the device's maximum texture size
(8192 px by default).

`--screenshot` needs no display, only a GPU adapter. A headless CI machine with a software
Vulkan driver (lavapipe) or Windows WARP should work, slowly.
