//! Deliberately broad planning estimates; live remaining time uses observed progress.
use std::time::Instant;
pub fn size(bytes: f64) -> String {
    if bytes >= 1_073_741_824. {
        format!("{:.1} GB", bytes / 1_073_741_824.)
    } else {
        format!("{:.0} MB", (bytes / 1_048_576.).max(1.))
    }
}
pub fn time(seconds: f64) -> String {
    let seconds = seconds.max(1.).ceil() as u64;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {}m", seconds / 3600, seconds % 3600 / 60)
    }
}
pub fn range(bytes: f64, seconds: f64) -> String {
    format!(
        "Estimated size {}–{} · time {}–{}",
        size(bytes * 0.6),
        size(bytes * 1.6),
        time(seconds * 0.5),
        time(seconds * 2.)
    )
}
pub fn remaining(start: Instant, progress: f32) -> String {
    if progress < 0.005 || start.elapsed().as_secs_f64() < 2. {
        return "Estimating time remaining…".into();
    }
    format!(
        "~{} remaining",
        time(
            start.elapsed().as_secs_f64() * (1. - progress.clamp(0., 1.) as f64) / progress as f64
        )
    )
}
/// Source-specific rough baseline, independent of the UI and without directory scans.
pub fn map(cell: f64, full: bool, textures: bool) -> (f64, f64) {
    let complexity = (4. / cell).powf(1.5);
    let bytes = (if full { 180. } else { 70. }) * 1_048_576. * complexity;
    let seconds = (if full { 180. } else { 45. }) * complexity;
    if textures {
        (bytes * 1.7, seconds * 2.2)
    } else {
        (bytes, seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finer_meshes_and_textures_increase_planning_estimates() {
        let a = map(4., false, false);
        let b = map(1., false, false);
        let c = map(1., true, true);
        assert!(a.0 < b.0 && a.1 < b.1);
        assert!(b.0 < c.0 && b.1 < c.1);
        assert!(remaining(Instant::now(), 0.).contains("Estimating"));
        assert!(
            remaining(Instant::now() - std::time::Duration::from_millis(9500), 0.5).contains("10s")
        );
    }
}
