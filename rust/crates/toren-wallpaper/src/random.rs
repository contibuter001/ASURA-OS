use serde_json::{json, Value};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

// randomRotation runs the timed random-wallpaper loop the picker's settings
// drive through wall.random_start/stop/status.
#[derive(Clone, Default)]
pub struct RandomRotation {
    pub interval: i64,
    pub types: Vec<String>,
    pub favourites_only: bool,
    pub running: bool,
    stop_tx: Option<mpsc::Sender<()>>,
}

impl RandomRotation {
    pub fn start(
        &mut self,
        interval_secs: i64,
        types: Vec<String>,
        fav_only: bool,
        tick: impl Fn() + Send + 'static,
    ) {
        let secs = if interval_secs < 5 { 5 } else { interval_secs };
        self.start_with(
            Duration::from_secs(secs as u64),
            secs,
            types,
            fav_only,
            tick,
        );
    }

    fn start_with(
        &mut self,
        interval: Duration,
        interval_secs: i64,
        types: Vec<String>,
        fav_only: bool,
        tick: impl Fn() + Send + 'static,
    ) {
        self.stop();
        self.interval = interval_secs;
        self.types = types;
        self.favourites_only = fav_only;
        self.running = true;
        let (tx, rx) = mpsc::channel::<()>();
        self.stop_tx = Some(tx);
        thread::spawn(move || loop {
            match rx.recv_timeout(interval) {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => tick(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        });
    }

    pub fn stop(&mut self) {
        self.stop_tx = None;
        self.running = false;
    }

    pub fn running(&self) -> bool {
        self.running
    }

    pub fn status(&self) -> Value {
        if !self.running {
            json!({"running": false})
        } else {
            json!({
                "running": true,
                "interval": self.interval,
                "types": self.types,
                "favourites_only": self.favourites_only,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_clamps_interval_and_status_reports_state() {
        let mut r = RandomRotation::default();
        let (_tx, _rx) = mpsc::channel::<()>();
        r.start(1, vec!["static".into()], true, || {});
        assert!(r.running());
        assert_eq!(
            r.status(),
            json!({"running": true, "interval": 5, "types": ["static"], "favourites_only": true})
        );
        r.stop();
        assert!(!r.running());
        assert_eq!(r.status(), json!({"running": false}));
        // Stopping twice is a no-op.
        r.stop();
        assert_eq!(r.status(), json!({"running": false}));
    }

    #[test]
    fn timer_ticks_until_stopped() {
        let mut r = RandomRotation::default();
        let (tx, rx) = mpsc::channel::<()>();
        r.start_with(Duration::from_millis(20), 5, vec![], false, move || {
            let _ = tx.send(());
        });
        for _ in 0..2 {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        r.stop();
        assert!(!r.running());
        assert_eq!(r.status(), json!({"running": false}));
    }
}
