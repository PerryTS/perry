//! Wall time per step of the derive, for the report line
//! (`PERRY_FACTS_REPORT=1`). One clock read per step.

pub(crate) struct Laps {
    last: std::time::Instant,
    pub(crate) steps: Vec<(&'static str, f64)>,
}

impl Laps {
    pub(crate) fn new() -> Laps {
        Laps {
            last: std::time::Instant::now(),
            steps: Vec::new(),
        }
    }

    /// The time since the last lap belongs to `step`.
    pub(crate) fn lap(&mut self, step: &'static str) {
        let now = std::time::Instant::now();
        let ms = (now - self.last).as_secs_f64() * 1000.0;
        self.last = now;
        self.steps.push((step, ms));
    }
}
