//! Frame measurements: the `--capture` benchmark summary and the
//! `STRANGE_ATTRACTORS_DEBUG_FRAMES` probe.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// Per-second counters for `STRANGE_ATTRACTORS_DEBUG_FRAMES`.
#[derive(Debug, Default)]
pub struct FrameProbe {
    /// Frames the GPU has finished, counted by `Queue::on_submitted_work_done`.
    pub gpu_completed: Arc<AtomicU32>,
    /// Wall clock from the first `ui()` pass.
    started: Option<Instant>,
    second_start: f64,
    ui_passes: u32,
    rendered_at_start: u32,
    completed_at_start: u32,
}

impl FrameProbe {
    /// Counts one `ui()` pass and prints the counters once a second. `rendered` is the running
    /// total of frames that reached the GPU callback.
    pub fn tick(&mut self, rendered: u32, occluded: Option<bool>, focused: Option<bool>) {
        let completed = self.gpu_completed.load(Ordering::Relaxed);
        let started = *self.started.get_or_insert_with(Instant::now);
        let now = started.elapsed().as_secs_f64();
        self.ui_passes += 1;
        if now - self.second_start >= 1.0 {
            eprintln!(
                "t={now:6.1}s ui_passes={:5} rendered={:5} gpu_done={:5} gpu_backlog={:5} occluded={occluded:?} focused={focused:?}",
                self.ui_passes,
                rendered.wrapping_sub(self.rendered_at_start),
                completed.wrapping_sub(self.completed_at_start),
                rendered.wrapping_sub(completed),
            );
            self.second_start = now;
            self.ui_passes = 0;
            self.rendered_at_start = rendered;
            self.completed_at_start = completed;
        }
    }
}

/// One frame's timings, in seconds.
#[derive(Clone, Copy, Debug)]
pub struct FrameSample {
    /// Wall time since the previous frame.
    pub interval: f32,
    /// egui's clock, to place the hitches in time.
    pub at: f64,
    /// CPU time inside `App::ui`.
    pub ui_cpu: f32,
    /// eframe's CPU time for the whole previous frame (ui, tessellation, GPU submission).
    pub frame_cpu: Option<f32>,
    /// The OS said the window was not visible.
    pub occluded: bool,
}

/// Frame timings for `--capture`, which prints a summary when it saves: a built-in benchmark.
#[derive(Debug, Default)]
pub struct FrameStats {
    samples: Vec<FrameSample>,
}

impl FrameStats {
    /// Frames ignored at start-up, while shaders compile and buffers are created.
    const IGNORE: usize = 120;
    /// Enough for minutes of 120 Hz without growing unbounded.
    const CAPACITY: usize = 1 << 16;
    /// A frame slower than this is a hitch: six refreshes at 120 Hz.
    const HITCH_MS: f32 = 50.0;
    /// One refresh of a 120 Hz display, the histogram's bucket width.
    const REFRESH_MS: f32 = 1000.0 / 120.0;
    /// A pause this long means the OS stopped showing the window.
    const STALL_MS: f32 = 1000.0;
    /// A median below this (500 fps) is faster than any display, so nothing paced the frames.
    const UNPACED_MS: f32 = 2.0;

    pub fn record(&mut self, sample: FrameSample) {
        if self.samples.len() < Self::CAPACITY + Self::IGNORE {
            self.samples.push(sample);
        }
    }

    pub fn summary(&self) -> String {
        let measured = self.samples.get(Self::IGNORE..).unwrap_or_default();
        let intervals = sorted_ms(measured.iter().map(|s| s.interval));
        // Buckets of whole 120 Hz refreshes: 1, 2, 3, 4-5, 6+ (the last are the hitches).
        let mut buckets = [0_usize; 5];
        for ms in &intervals {
            let refreshes = (ms / Self::REFRESH_MS).round();
            let bucket = match refreshes {
                r if r <= 1.0 => 0,
                r if r <= 2.0 => 1,
                r if r <= 3.0 => 2,
                r if r <= 5.0 => 3,
                _ => 4,
            };
            buckets[bucket] += 1;
        }
        let hitches: Vec<String> = measured
            .iter()
            .enumerate()
            .filter(|(_, s)| s.interval * 1000.0 > Self::HITCH_MS)
            .take(12)
            .map(|(i, s)| {
                let frame = i + Self::IGNORE;
                format!("#{frame}@{:.2}s={:.0}ms", s.at, s.interval * 1000.0)
            })
            .collect();
        format!(
            "{}\n{}\n{}\n refreshes: 1:{} 2:{} 3:{} 4-5:{} 6+:{}  (frames by interval, in 120 Hz refreshes)\n   hitches: {}\n   verdict: {}",
            describe("interval", &intervals),
            describe("ui() cpu", &sorted_ms(measured.iter().map(|s| s.ui_cpu))),
            describe(
                "frame cpu",
                &sorted_ms(measured.iter().filter_map(|s| s.frame_cpu))
            ),
            buckets[0],
            buckets[1],
            buckets[2],
            buckets[3],
            buckets[4],
            if hitches.is_empty() {
                "none".to_owned()
            } else {
                hitches.join(" ")
            },
            Self::verdict(measured, &intervals),
        )
    }

    /// A window the compositor isn't showing is neither vsync-paced nor representative. The OS
    /// doesn't always report that, so implausible timings count as hidden too.
    fn verdict(measured: &[FrameSample], intervals: &[f32]) -> String {
        let (Some(max), Some(median)) = (intervals.last(), intervals.get(intervals.len() / 2))
        else {
            return format!(
                "INVALID: too short; the first {} frames are start-up, so use more --frames",
                Self::IGNORE
            );
        };
        let occluded = measured.iter().filter(|s| s.occluded).count();
        if occluded > 0 {
            format!("INVALID: the window was hidden for {occluded} frames; rerun with it visible")
        } else if *max > Self::STALL_MS || *median < Self::UNPACED_MS {
            "INVALID: the window was probably hidden or occluded; rerun with it visible".to_owned()
        } else {
            "valid".to_owned()
        }
    }
}

fn sorted_ms(seconds: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut ms: Vec<f32> = seconds.map(|v| v * 1000.0).collect();
    ms.sort_by(f32::total_cmp);
    ms
}

fn describe(name: &str, sorted: &[f32]) -> String {
    if sorted.is_empty() {
        return format!("{name:>10}: no samples");
    }
    let at = |q: f32| sorted[percentile_index(sorted.len(), q)];
    format!(
        "{name:>10}: median {:6.2} ms   p95 {:6.2} ms   max {:6.2} ms",
        at(0.5),
        at(0.95),
        at(1.0)
    )
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "q is in 0..=1 and len is a frame count far below 2^24"
)]
fn percentile_index(len: usize, q: f32) -> usize {
    (((len - 1) as f32) * q.clamp(0.0, 1.0)).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Window {
        Visible,
        Hidden,
    }

    fn summary(frames: usize, interval: f32, window: Window) -> String {
        let mut stats = FrameStats::default();
        for _ in 0..frames {
            stats.record(FrameSample {
                interval,
                at: 0.0,
                ui_cpu: 0.001,
                frame_cpu: None,
                occluded: window == Window::Hidden,
            });
        }
        stats.summary()
    }

    #[test]
    fn visible_windows_are_valid_at_any_refresh_rate() {
        for hz in [30.0, 60.0, 120.0, 165.0, 240.0, 360.0] {
            let text = summary(300, 1.0 / hz, Window::Visible);
            assert!(text.ends_with("verdict: valid"), "{hz} Hz: {text}");
        }
    }

    #[test]
    fn hidden_unpaced_and_short_runs_are_invalid() {
        assert!(
            summary(300, 1.0 / 60.0, Window::Hidden).contains("INVALID: the window was hidden")
        );
        assert!(summary(300, 0.0008, Window::Visible).contains("INVALID: the window was probably"));
        assert!(summary(90, 1.0 / 60.0, Window::Visible).contains("INVALID: too short"));
    }
}
