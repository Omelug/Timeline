use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use web_time::Instant;

const MAX_SAMPLES: usize = 300;

pub struct Profiler {
    sections: HashMap<&'static str, VecDeque<f64>>, // rolling last MAX_SAMPLES samples per section
    frame_times: VecDeque<f64>,                     // rolling last MAX_SAMPLES frame durations (ms)
    frame_start: Option<Instant>,
    total_frames: u64,
    #[cfg(not(target_arch = "wasm32"))]
    last_dump: Instant,
    #[cfg(not(target_arch = "wasm32"))]
    dump_path: PathBuf,
}

impl Profiler {
    pub fn new(dump_path: PathBuf) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(parent) = dump_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        #[cfg(target_arch = "wasm32")]
        let _ = dump_path;
        Self {
            sections: HashMap::new(),
            frame_times: VecDeque::new(),
            frame_start: None,
            total_frames: 0,
            #[cfg(not(target_arch = "wasm32"))]
            last_dump: Instant::now(),
            #[cfg(not(target_arch = "wasm32"))]
            dump_path,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame_start = Some(Instant::now());
    }

    pub fn end_frame(&mut self) {
        if let Some(t) = self.frame_start.take() {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            self.frame_times.push_back(ms);
            if self.frame_times.len() > MAX_SAMPLES {
                self.frame_times.pop_front();
            }
        }
        self.total_frames += 1;
    }

    pub fn record(&mut self, name: &'static str, elapsed: std::time::Duration) {
        let v = self.sections.entry(name).or_default();
        v.push_back(elapsed.as_secs_f64() * 1000.0);
        if v.len() > MAX_SAMPLES {
            v.pop_front();
        }
    }

    /// Returns sorted stats: (name, avg_ms, max_ms) — for in-app display.
    pub fn stats(&self) -> Vec<(&'static str, f64, f64)> {
        let mut rows: Vec<(&'static str, f64, f64)> = self
            .sections
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(name, v)| {
                let avg = v.iter().sum::<f64>() / v.len() as f64;
                let max = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                (*name, avg, max)
            })
            .collect();
        rows.sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap()); // sort by avg desc
        rows
    }

    pub fn fps(&self) -> f64 {
        if self.frame_times.len() < 2 {
            return 0.0;
        }
        let avg_ms = self.frame_times.iter().sum::<f64>() / self.frame_times.len() as f64;
        if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 }
    }

    pub fn total_frames(&self) -> u64 {
        self.total_frames
    }

    #[cfg(target_arch = "wasm32")]
    pub fn maybe_dump(&mut self) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub fn maybe_dump(&mut self) {
        if self.last_dump.elapsed().as_secs() < 5 {
            return;
        }
        self.last_dump = Instant::now();
        let mut rows = self.stats();
        // also include frame time
        if !self.frame_times.is_empty() {
            let avg = self.frame_times.iter().sum::<f64>() / self.frame_times.len() as f64;
            let max = self
                .frame_times
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            rows.insert(0, ("frame", avg, max));
        }
        let mut out = format!(
            "{{\"timestamp\":\"{}\",\"total_frames\":{},\"fps\":{:.1},\"sections\":{{",
            chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S"),
            self.total_frames,
            self.fps(),
        );
        for (i, (name, avg, max)) in rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "\"{}\":{{\"avg_ms\":{:.2},\"max_ms\":{:.2}}}",
                name, avg, max
            ));
        }
        out.push_str("}}");
        std::fs::write(&self.dump_path, out).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn profiler() -> Profiler {
        Profiler::new(std::env::temp_dir().join("timeline_profiler_unused.json"))
    }

    #[test]
    fn record_keeps_rolling_window() {
        let mut p = profiler();
        for _ in 0..MAX_SAMPLES + 5 {
            p.record("work", Duration::from_millis(1));
        }
        p.record("work", Duration::from_millis(6));
        let rows = p.stats();
        assert_eq!(rows.len(), 1);
        let (name, avg, max) = rows[0];
        assert_eq!(name, "work");
        assert!((max - 6.0).abs() < 1e-9);
        let expected_avg = (299.0 * 1.0 + 6.0) / MAX_SAMPLES as f64;
        assert!((avg - expected_avg).abs() < 1e-9);
    }

    #[test]
    fn stats_are_sorted_by_average_desc_and_skip_empty() {
        let mut p = profiler();
        p.record("slow", Duration::from_millis(10));
        p.record("fast", Duration::from_millis(2));
        p.record("empty", Duration::from_millis(0));
        let rows = p.stats();
        let names: Vec<&str> = rows.iter().map(|(n, ..)| *n).collect();
        assert_eq!(names, vec!["slow", "fast", "empty"]);
        assert!(rows[0].1 > rows[1].1);
        assert_eq!(rows[1].2, 2.0);
    }

    #[test]
    fn fps_is_zero_until_two_frames_then_positive() {
        let mut p = profiler();
        assert_eq!(p.fps(), 0.0);
        p.end_frame();
        assert_eq!(p.fps(), 0.0);
        p.begin_frame();
        p.end_frame();
        p.begin_frame();
        p.end_frame();
        assert!(p.fps() > 0.0);
        assert_eq!(p.total_frames(), 3);
    }
}
