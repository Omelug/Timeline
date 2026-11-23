use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

pub struct Profiler {
    sections: HashMap<&'static str, Vec<f64>>, // rolling last 300 frames per section
    last_dump: Instant,
    dump_path: PathBuf,
}

impl Profiler {
    pub fn new(dump_path: PathBuf) -> Self {
        std::fs::create_dir_all(dump_path.parent().unwrap()).ok();
        Self { sections: HashMap::new(), last_dump: Instant::now(), dump_path }
    }

    pub fn record(&mut self, name: &'static str, elapsed: std::time::Duration) {
        let v = self.sections.entry(name).or_default();
        v.push(elapsed.as_secs_f64() * 1000.0);
        if v.len() > 300 { v.remove(0); }
    }

    pub fn maybe_dump(&mut self) {
        if self.last_dump.elapsed().as_secs() < 5 { return; }
        self.last_dump = Instant::now();
        let mut out = format!(
            "{{\"timestamp\":\"{}\",\"sections\":{{",
            chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S")
        );
        let mut first = true;
        for (name, vals) in &self.sections {
            if vals.is_empty() { continue; }
            let avg = vals.iter().sum::<f64>() / vals.len() as f64;
            let max = vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            if !first { out.push(','); }
            first = false;
            out.push_str(&format!(
                "\"{}\":{{\"avg_ms\":{:.2},\"max_ms\":{:.2}}}",
                name, avg, max
            ));
        }
        out.push_str("}}");
        std::fs::write(&self.dump_path, out).ok();
    }
}
