use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(super) struct CommitRequest {
    requested: bool,
    observing: bool,
    yield_until: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BeforeWaiting {
    Idle,
    Commit,
    YieldFor(Duration),
}

impl CommitRequest {
    #[cfg(test)]
    pub(super) fn requested(&self) -> bool {
        self.requested
    }

    pub(super) fn request(&mut self) -> bool {
        self.requested = true;
        !std::mem::replace(&mut self.observing, true)
    }

    pub(super) fn yield_until(&mut self, until: Instant) {
        if self.requested {
            self.yield_until = Some(until);
        }
    }

    pub(super) fn take(&mut self) -> bool {
        let requested = std::mem::take(&mut self.requested);
        if requested {
            self.observing = false;
            self.yield_until = None;
        }
        requested
    }

    pub(super) fn before_waiting(&mut self, closed: bool, now: Instant) -> BeforeWaiting {
        if closed || !self.requested {
            self.observing = false;
            self.yield_until = None;
            return BeforeWaiting::Idle;
        }
        match self.yield_until {
            Some(until) if until > now => BeforeWaiting::YieldFor(until - now),
            _ => {
                self.yield_until = None;
                self.observing = false;
                BeforeWaiting::Commit
            }
        }
    }

    pub(super) fn observer_failed(&mut self, closed: bool) -> bool {
        self.observing = false;
        !closed && self.requested
    }
}

