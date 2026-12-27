# Strange attractors

About a million particles integrated with RK4 in a wgpu compute shader. They are drawn
additively into an HDR buffer that fades a little each frame, which leaves glowing trails. The
window is egui on wgpu, with live controls in a floating panel.

![The default launch: Aizawa, ink-drop mode](screenshots/window.png)

Six attractors are built in: Lorenz, Aizawa, Thomas, Halvorsen, Dadras and Rössler. By
default every particle starts as a single tiny **ink drop**; sensitive dependence on initial
conditions stretches and folds it into filaments across the attractor. In the window the drop
is released again every 20 s (the **Re-drop** slider; 0 turns it off), because a fully mixed
attractor is less striking than one being spread. **Scatter** starts the particles as a cloud
that collapses onto the attractor instead.

## Gallery

| | | |
|---|---|---|
| ![Aizawa](screenshots/aizawa.png) | ![Lorenz](screenshots/lorenz.png) | ![Thomas](screenshots/thomas.png) |
| **Aizawa** `--frames 4200` | **Lorenz** `--frames 600 --palette ember` | **Thomas** `--frames 1800 --spawn cloud --palette ember` |
| ![Halvorsen](screenshots/halvorsen.png) | ![Dadras](screenshots/dadras.png) | ![Rössler](screenshots/rossler.png) |
| **Halvorsen** `--frames 900 --spawn cloud --palette ember` | **Dadras** `--frames 4200 --palette ember` | **Rössler** `--frames 4200` |

Each image is `--screenshot <png> --size 1600x1000 --attractor <name>` plus the flags shown.

## Run

```sh
cargo run --release
cargo run --release -- --attractor lorenz --palette ember --particles 2097152
```

| Input | Action |
|---|---|
| drag / scroll or pinch | orbit / zoom |
| `1`-`6` | choose the attractor |
| `R` | reseed in the current mode |
| `D` / `C` | ink drop / scatter cloud |
| `Space`, `A`, `P` | pause, auto-rotate, next palette |
| `S` | save the window as `attractor-<time>.png`, in the current directory (in `~/Pictures` when started from Finder) |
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
  vsync-pace a hidden window. The first 120 frames are start-up and are not measured, so a run
  needs more than that.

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
| `src/stats.rs` | Frame timings: the `--capture` summary and the debug probe |
| `src/headless.rs` | `--screenshot`: the same `GpuSim` on its own wgpu device |

Each frame:
1. `simulate` advances every particle by `rate × speed × dt` of simulated time, in RK4
   substeps (4 at normal speed, up to 12 at the fastest), and stores its speed for colouring.
2. A fullscreen pass multiplies the `Rgba16Float` history by the trail factor, using the blend
   constant.
3. Particles are drawn as additive points. Colour is a cosine palette indexed by
   `speed / (speed + median speed)`. Brightness is normalised for particle count, resolution
   and trail length, so changing those sliders does not change the exposure.
   When single splats would be too faint for 16-bit floats, a random share of the particles is
   drawn each frame, each brighter.
4. `composite_fs` tonemaps (`1 - exp(-x)`), adds a soft glow and vignette, and dithers in gamma
   space.

Each attractor's centre, scale and median speed were measured by integrating 4,000
trajectories; Rössler's centre was then lowered by hand to suit its flat disc. Unit tests check
the framing and the median speed against a CPU copy of the shader's equations.

## Checks

`cargo test` needs no GPU. The tests parse and validate the WGSL with naga and check the Rust
`Params` struct field by field against the shader's uniform layout. They also integrate every
attractor to check it stays bounded, and cover the camera, palettes, settings maths, frame
statistics and CLI.

The project was scaffolded with `ohmyrust new egui` and uses its strict lints.

Built on eframe 0.38 / egui 0.38 / wgpu 30, which needs Rust 1.95 or newer.

## Release builds

```sh
just bundle-macos   # universal Strange attractors.app, zipped
just build-cross    # Linux x86-64 and ARM64 .tar.gz, Windows x64 .zip (needs Docker)
```

Both write to `target/dist`. The cross build runs in a Debian 11 container
(`packaging/cross/Dockerfile`), so the host needs only Docker; on Apple Silicon, colima's default
VM is enough. The macOS script needs the `x86_64-apple-darwin` target from rustup.

The macOS app is ad-hoc signed, not notarized, so macOS blocks a downloaded copy. Allow it in
System Settings → Privacy & Security → Open Anyway, or remove the quarantine flag:
`xattr -dr com.apple.quarantine "Strange attractors.app"`.
Windows SmartScreen warns about the unsigned `.exe` in the same way.

## Where it runs

Tested on macOS 27 on an Apple M5 Pro (Metal), natively and as Intel code under Rosetta. The
Windows build is tested in a VMware Windows 11 VM. The Linux release binaries are tested headless,
on Mesa's software Vulkan (lavapipe) in Debian 12 containers; their window path has not been run.

| Platform | Status | Notes |
|---|---|---|
| macOS (Apple Silicon, Intel) | Runs | Metal. One universal `.app`, built for macOS 11 and later; only macOS 27 is tested. |
| Windows 10/11 (x64) | Runs | DX12, Vulkan or OpenGL; tested in a VMware Windows 11 VM. Started from a terminal, the release build prints there, but the prompt returns at once, before the output. ARM64 Windows runs the x64 build under emulation. |
| Linux (x86-64, ARM64), X11 or Wayland | Headless render tested | Needs a Vulkan driver (Mesa RADV/ANV, NVIDIA) or desktop OpenGL 4.3. glibc 2.31 or newer (Debian 11, Ubuntu 20.04). |
| Browser | Not as-is | The renderer would work on WebGPU, but the app uses `std::fs`, `SystemTime` and `pollster`, and has no web entry point. WebGL2 can't run it. |
| iOS / Android | No | No mobile entry point; eframe doesn't target iOS. |

The GPU must support **compute shaders and storage buffers in the vertex stage**: Vulkan, Metal
or DX12 class hardware from roughly 2015 on, or desktop OpenGL 4.3 (VMware's virtual GPU, Mesa).
WebGL2 and GLES 3.0 adapters fail, which includes the Raspberry Pi's GL driver. The app checks
the adapter and the device limits at startup and says so, rather than panicking. Default limits cover 4M particles (a
64 MB storage buffer), and the HDR target is capped at the device's maximum texture size
(8192 px by default).

`--screenshot` needs no display, only a GPU adapter. A headless CI machine with a software
Vulkan driver (lavapipe) or Windows WARP should work, slowly.

## License

MIT. See [LICENSE](LICENSE).
