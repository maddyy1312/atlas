//! One-result background jobs. Streaming import progress owns a separate channel.
use eframe::egui;
use std::sync::mpsc::{self, Receiver};

/// Repaint even when a worker unwinds, so its disconnected channel can be handled.
struct Repaint(egui::Context);
impl Drop for Repaint {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}
pub fn spawn<T: Send + 'static>(
    ctx: egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _repaint = Repaint(ctx);
        let _ = tx.send(work());
    });
    rx
}
/// Empty/absent jobs return None; both completion and disconnection clear the slot.
pub fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<Result<T, &'static str>> {
    let result = match slot.as_ref()?.try_recv() {
        Ok(value) => Ok(value),
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Err("Background worker stopped before returning a result.")
        }
    };
    *slot = None;
    Some(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_completed_and_disconnected_jobs_have_distinct_states() {
        let (tx, rx) = mpsc::channel();
        let mut job = Some(rx);
        assert!(poll(&mut job).is_none());
        assert!(job.is_some());
        tx.send(7).unwrap();
        assert_eq!(poll(&mut job), Some(Ok(7)));
        assert!(job.is_none());
        let (tx, rx) = mpsc::channel::<()>();
        let mut job = Some(rx);
        drop(tx);
        assert!(poll(&mut job).unwrap().is_err());
        assert!(job.is_none());
    }
}
