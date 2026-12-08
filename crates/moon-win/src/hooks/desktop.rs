use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// Every input-desktop notification closes the previous generation immediately.
/// Only an authoritative check by the daemon can open that exact generation.
#[derive(Clone)]
pub struct InputDesktop(Arc<AtomicU64>);

impl InputDesktop {
    pub fn new(interactive: bool) -> Self {
        Self(Arc::new(AtomicU64::new(u64::from(!interactive))))
    }

    pub fn generation(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub fn current(&self) -> Option<u64> {
        let generation = self.generation();
        generation.is_multiple_of(2).then_some(generation)
    }

    pub fn invalidate(&self) -> u64 {
        // A second boundary while closed must also invalidate an outstanding
        // WTS/desktop check, even if Windows is already back on Default.
        let close = |generation: u64| generation.wrapping_add(2) | 1;
        close(self.0.update(Ordering::AcqRel, Ordering::Acquire, close))
    }

    pub fn resume(&self, closed: u64) -> bool {
        !closed.is_multiple_of(2)
            && self
                .0
                .compare_exchange(
                    closed,
                    closed.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_desktop_check_cannot_reopen_or_reuse_an_earlier_generation() {
        let desktop = InputDesktop::new(true);
        let old = desktop.current().unwrap();
        let away = desktop.invalidate();
        let back = desktop.invalidate();
        assert!(!desktop.resume(away));
        assert_eq!(desktop.current(), None);
        assert!(desktop.resume(back));
        assert_ne!(desktop.current(), Some(old));
        assert!(!desktop.resume(back));
    }
}
