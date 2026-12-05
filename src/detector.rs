use log::{debug, info};

use crate::config;

const HISTORY_LEN: usize =
    (config::EDGE_MAX_TRANSITION_MS / config::ADC_SAMPLE_INTERVAL_MS) as usize + 1;
const TOLERANCE_MS: u64 =
    (config::BLINK_EDGE_INTERVAL_MS * config::BLINK_TIMING_TOLERANCE_PERCENT).div_ceil(100);
pub const MIN_BLINK_INTERVAL_MS: u64 = config::BLINK_EDGE_INTERVAL_MS - TOLERANCE_MS;
pub const MAX_BLINK_INTERVAL_MS: u64 = config::BLINK_EDGE_INTERVAL_MS + TOLERANCE_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Rising,
    Falling,
}

impl Edge {
    fn opposite(self) -> Self {
        match self {
            Self::Rising => Self::Falling,
            Self::Falling => Self::Rising,
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    ts_ms: u64,
    mv: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    WaitingSecondEdge {
        first_edge: Edge,
        first_edge_ms: u64,
    },
}

pub struct BlinkDetector {
    history: [Option<Sample>; HISTORY_LEN],
    head: usize,
    state: State,
}

impl BlinkDetector {
    pub const fn new() -> Self {
        Self {
            history: [None; HISTORY_LEN],
            head: 0,
            state: State::Idle,
        }
    }

    pub fn reset(&mut self) {
        self.history = [None; HISTORY_LEN];
        self.head = 0;
        self.state = State::Idle;
    }

    pub fn update(&mut self, now_ms: u64, mv: i32) -> bool {
        if let State::WaitingSecondEdge {
            first_edge,
            first_edge_ms,
        } = self.state
        {
            let elapsed = now_ms.saturating_sub(first_edge_ms);
            if elapsed > MAX_BLINK_INTERVAL_MS {
                debug!(
                    "Blink window expired ({} ms > {} ms since {:?} edge); returning to Idle",
                    elapsed, MAX_BLINK_INTERVAL_MS, first_edge
                );
                self.state = State::Idle;
            }
        }

        let (min_mv, max_mv) = self.window_min_max(now_ms, mv);
        self.push_sample(Sample { ts_ms: now_ms, mv });

        let rise_mv = mv - min_mv;
        let fall_mv = max_mv - mv;

        let detected_edge = if rise_mv >= config::EDGE_THRESHOLD_MV && rise_mv >= fall_mv {
            Some(Edge::Rising)
        } else if fall_mv >= config::EDGE_THRESHOLD_MV {
            Some(Edge::Falling)
        } else {
            None
        };

        let Some(edge) = detected_edge else {
            return false;
        };

        match self.state {
            State::Idle => {
                debug!(
                    "First edge detected: {:?} at {} ms (mv={}, rise={} mV, fall={} mV)",
                    edge, now_ms, mv, rise_mv, fall_mv
                );
                self.keep_only_sample(Sample { ts_ms: now_ms, mv });
                self.state = State::WaitingSecondEdge {
                    first_edge: edge,
                    first_edge_ms: now_ms,
                };
                false
            }
            State::WaitingSecondEdge {
                first_edge,
                first_edge_ms,
            } => {
                let elapsed = now_ms.saturating_sub(first_edge_ms);

                if edge == first_edge {
                    // Ignore additional samples from the same transition slope.
                    if elapsed > config::EDGE_MAX_TRANSITION_MS {
                        debug!(
                            "New same-direction {:?} edge at {} ms (prev {} ms ago); restarting window",
                            edge, now_ms, elapsed
                        );
                        self.keep_only_sample(Sample { ts_ms: now_ms, mv });
                        self.state = State::WaitingSecondEdge {
                            first_edge: edge,
                            first_edge_ms: now_ms,
                        };
                    }
                    return false;
                }

                if edge == first_edge.opposite() && elapsed >= MIN_BLINK_INTERVAL_MS {
                    info!(
                        "YubiKey blink detected! {:?} -> {:?} after {} ms (expected {}..={} ms, mv={})",
                        first_edge, edge, elapsed, MIN_BLINK_INTERVAL_MS, MAX_BLINK_INTERVAL_MS, mv
                    );
                    self.reset();
                    return true;
                }

                debug!(
                    "Opposite {:?} edge arrived too early ({} ms < {} ms min); restarting window from this edge",
                    edge, elapsed, MIN_BLINK_INTERVAL_MS
                );
                self.keep_only_sample(Sample { ts_ms: now_ms, mv });
                self.state = State::WaitingSecondEdge {
                    first_edge: edge,
                    first_edge_ms: now_ms,
                };
                false
            }
        }
    }

    fn push_sample(&mut self, sample: Sample) {
        self.history[self.head] = Some(sample);
        self.head = (self.head + 1) % HISTORY_LEN;
    }

    fn keep_only_sample(&mut self, sample: Sample) {
        self.history = [None; HISTORY_LEN];
        self.history[0] = Some(sample);
        self.head = 1 % HISTORY_LEN;
    }

    fn window_min_max(&self, now_ms: u64, current_mv: i32) -> (i32, i32) {
        let mut min_mv = current_mv;
        let mut max_mv = current_mv;

        for entry in self.history.iter().flatten() {
            if now_ms.saturating_sub(entry.ts_ms) <= config::EDGE_MAX_TRANSITION_MS {
                min_mv = min_mv.min(entry.mv);
                max_mv = max_mv.max(entry.mv);
            }
        }

        (min_mv, max_mv)
    }
}
