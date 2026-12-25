use std::collections::VecDeque;

const MAX_HISTORY_POINTS: usize = 120;
const MAX_FRAME_WINDOW: usize = 2400;
const STALE_TIMEOUT_MS: u64 = 1500;

#[derive(Debug, Clone, Default)]
pub struct FrameMetrics {
    pub fps: f32,
    pub frametime_ms: f32,
    pub fps_1_low: f32,
    pub fps_0_1_low: f32,
    pub history: Vec<f32>,
}

/// Acumulador de tiempos de frame (compartido entre captura ETW y Hook IPC).
#[derive(Debug)]
pub struct FrameStatsAccumulator {
    window_us: VecDeque<(u64, u32)>,
    history_ms: VecDeque<f32>,
    last_frame_ms: u64,
}

impl Default for FrameStatsAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameStatsAccumulator {
    pub fn new() -> Self {
        Self {
            window_us: VecDeque::with_capacity(512),
            history_ms: VecDeque::with_capacity(MAX_HISTORY_POINTS),
            last_frame_ms: 0,
        }
    }

    pub fn clear(&mut self) {
        self.window_us.clear();
        self.history_ms.clear();
        self.last_frame_ms = 0;
    }

    /// Registra un nuevo frame con su timestamp en ms y su duración en microsegundos.
    pub fn push_frame(&mut self, now_ms: u64, duration_us: u32) {
        // Descartar deltas absurdos (>2s o 0us) causados por pausas o cambio de escena.
        if duration_us < 100 || duration_us > 2_000_000 {
            return;
        }
        self.last_frame_ms = now_ms;
        self.window_us.push_back((now_ms, duration_us));
        while self.window_us.len() > MAX_FRAME_WINDOW {
            self.window_us.pop_front();
        }

        let ft_ms = duration_us as f32 / 1000.0;
        self.history_ms.push_back(ft_ms);
        while self.history_ms.len() > MAX_HISTORY_POINTS {
            self.history_ms.pop_front();
        }

        self.prune_old(now_ms);
    }

    fn prune_old(&mut self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(2000);
        while let Some(&(ts, _)) = self.window_us.front() {
            if ts < cutoff {
                self.window_us.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn snapshot(&mut self, now_ms: u64) -> FrameMetrics {
        if self.last_frame_ms == 0 || now_ms.saturating_sub(self.last_frame_ms) > STALE_TIMEOUT_MS {
            return FrameMetrics {
                history: self.history_ms.iter().copied().collect(),
                ..Default::default()
            };
        }

        self.prune_old(now_ms);
        if self.window_us.is_empty() {
            return FrameMetrics::default();
        }

        let recent_cutoff = now_ms.saturating_sub(1000);
        let mut recent_sum_us: u64 = 0;
        let mut recent_count: usize = 0;
        let mut sorted: Vec<u32> = Vec::with_capacity(self.window_us.len());

        for &(ts, dt) in &self.window_us {
            sorted.push(dt);
            if ts >= recent_cutoff {
                recent_sum_us += dt as u64;
                recent_count += 1;
            }
        }

        let avg_us = if recent_count > 0 {
            recent_sum_us as f32 / recent_count as f32
        } else {
            let sum: u64 = sorted.iter().map(|&v| v as u64).sum();
            sum as f32 / sorted.len() as f32
        };

        sorted.sort_unstable();
        let len = sorted.len();
        let p99_idx = ((len as f32 * 0.99).floor() as usize).min(len - 1);
        let p999_idx = ((len as f32 * 0.999).floor() as usize).min(len - 1);

        let last_ft_ms = self.history_ms.back().copied().unwrap_or(avg_us / 1000.0);
        let fps = if avg_us > 0.0 { 1_000_000.0 / avg_us } else { 0.0 };
        let fps_1_low = if sorted[p99_idx] > 0 {
            1_000_000.0 / sorted[p99_idx] as f32
        } else {
            0.0
        };
        let fps_0_1_low = if sorted[p999_idx] > 0 {
            1_000_000.0 / sorted[p999_idx] as f32
        } else {
            0.0
        };

        FrameMetrics {
            fps,
            frametime_ms: last_ft_ms,
            fps_1_low,
            fps_0_1_low,
            history: self.history_ms.iter().copied().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_fps_and_percentiles_accurately() {
        let mut acc = FrameStatsAccumulator::new();
        // 99 frames de ~10 ms (100 FPS) + 1 frame lento de 40 ms (25 FPS)
        let mut now = 1000u64;
        for i in 0..100 {
            let us = if i == 50 { 40_000 } else { 10_000 };
            acc.push_frame(now, us);
            now += (us / 1000) as u64;
        }
        let m = acc.snapshot(now);
        assert!(m.fps > 92.0 && m.fps < 101.0, "fps was {}", m.fps);
        assert!((m.fps_1_low - 25.0).abs() < 1.0, "1% low was {}", m.fps_1_low);
        assert_eq!(m.history.len(), 100);
    }

    #[test]
    fn stale_frames_zero_out_fps() {
        let mut acc = FrameStatsAccumulator::new();
        acc.push_frame(100, 16_667);
        let m = acc.snapshot(3000);
        assert_eq!(m.fps, 0.0);
        assert_eq!(m.frametime_ms, 0.0);
    }
}
