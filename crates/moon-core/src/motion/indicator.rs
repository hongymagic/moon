//! Horizontal workspace highlight, in bar-local physical pixels and seconds.
use crate::geometry::Rect;
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub left: f64,
    pub right: f64,
}

impl From<Rect> for Span {
    fn from(rect: Rect) -> Self {
        Self { left: rect.x.into(), right: rect.right().into() }
    }
}

impl Span {
    pub fn center(self) -> f64 {
        self.left.midpoint(self.right)
    }
}

/// A time-local cubic, with time measured from `begin`.
#[derive(Clone, Copy, Debug)]
pub struct Cubic {
    pub begin: f64,
    pub coefficients: [f64; 4],
}

/// One bounded trajectory, regardless of how many times it is interrupted.
/// The two edges share a spring so a change of button width keeps the marker centered.
#[derive(Clone, Copy, Debug)]
pub struct IndicatorMotion {
    from: Span,
    pub target: Span,
    peak: f64,
    decay: f64,
    speed: f64,
}

impl IndicatorMotion {
    const STEPS: usize = 12;
    const RETURN: f64 = 0.080;

    pub fn new(from: Rect, to: Rect, scale: f64) -> Self {
        Self::launch(from.into(), to.into(), 0.0, scale, None)
    }

    /// Keep the same phase and deadline if neighboring widgets resize the
    /// workspace row. The destination follows its actual rounded layout.
    pub fn reflow(&mut self, old_width: i32, new_width: i32, target: Rect, scale: f64) {
        let target = Span::from(target);
        if old_width == new_width && self.target == target {
            return;
        }
        let ratio = f64::from(new_width.max(1)) / f64::from(old_width.max(1));
        let from = Span { left: self.from.left * ratio, right: self.from.right * ratio };
        // Reapply travel and width limits even if the row grew dramatically.
        *self = Self::launch(from, target, self.speed / self.peak, scale, Some(self.peak));
    }

    pub fn retarget(&self, elapsed: f64, to: Rect, scale: f64) -> Self {
        let (left, vl) = self.sample(elapsed, |s| s.left);
        let (right, vr) = self.sample(elapsed, |s| s.right);
        let from = Span { left, right };
        let target = Span::from(to);
        // Project the two edge velocities onto the new path, including resizes.
        let dl = target.left - left;
        let dr = target.right - right;
        let speed = (vl * dl + vr * dr) / (dl * dl + dr * dr).max(1.0);
        Self::launch(from, target, speed, scale, None)
    }

    fn launch(from: Span, target: Span, speed: f64, scale: f64, peak: Option<f64>) -> Self {
        let distance = (from.left - target.left).abs().max((from.right - target.right).abs());
        let scale = scale.max(1.0);
        let peak =
            peak.unwrap_or_else(|| 0.110 + 0.050 * (distance / (360.0 * scale)).min(1.0).sqrt());
        // The first overshoot from rest is exp(-decay). Limit it by both DPI
        // and the destination width, even for tightly packed, unequal buttons.
        let bounce = (3.0 * scale).min((target.right - target.left) * 0.15);
        let decay = -(bounce / distance.max(1.0)).clamp(1e-9, 0.065).ln();
        // Keep forward momentum. Brake hard on reversals and when a burst
        // selects a button very close to the current position.
        // A compressed button can be narrower than one DIP. Avoid collapsing
        // it when a reversal briefly carries its edges away from a wider target.
        let brake = (90.0 * scale.min(from.right - from.left) / distance.max(1.0)).min(0.25);
        let speed = (speed * peak).clamp(-brake, 2.0);
        Self { from, target, peak, decay, speed }
    }

    pub fn duration(&self) -> f64 {
        self.peak + Self::RETURN
    }

    // Closed-form underdamped response and derivative up to the first bounce.
    // One final Hermite segment absorbs the rebound at exactly zero velocity.
    fn key(&self, index: usize) -> (f64, f64, f64) {
        if index > Self::STEPS {
            return (self.duration(), 1.0, 0.0);
        }
        let t = index as f64 / Self::STEPS as f64;
        let (sin, cos) = (PI * t).sin_cos();
        let envelope = (-self.decay * t).exp();
        let b = (self.decay - self.speed) / PI;
        let progress = 1.0 - envelope * (cos + b * sin);
        let velocity = envelope * (self.speed * cos + (PI + self.decay * b) * sin) / self.peak;
        (t * self.peak, progress, velocity)
    }

    /// Emit the same piecewise curve that is sampled on interruption. The
    /// compositor evaluates these at its own refresh rate, without frame timers.
    pub fn cubics(&self, project: fn(Span) -> f64) -> impl Iterator<Item = Cubic> {
        let start = project(self.from);
        let delta = project(self.target) - start;
        let mut previous = self.key(0);
        (1..=Self::STEPS + 1).map(move |index| {
            let (begin, x, v) = previous;
            previous = self.key(index);
            let (end, y, w) = previous;
            let dt = end - begin;
            let slope = (y - x) / dt;
            Cubic {
                begin,
                coefficients: [
                    start + delta * x,
                    delta * v,
                    delta * (3.0 * slope - 2.0 * v - w) / dt,
                    delta * (v + w - 2.0 * slope) / (dt * dt),
                ],
            }
        })
    }

    fn sample(&self, elapsed: f64, project: fn(Span) -> f64) -> (f64, f64) {
        if !elapsed.is_finite() || elapsed >= self.duration() {
            return (project(self.target), 0.0);
        }
        let elapsed = elapsed.max(0.0);
        let segment = self.cubics(project).take_while(|c| c.begin <= elapsed).last().unwrap();
        let t = elapsed - segment.begin;
        let [a, b, c, d] = segment.coefficients;
        (a + t * (b + t * (c + t * d)), b + t * (2.0 * c + 3.0 * t * d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(x: i32, width: i32) -> Rect {
        Rect::new(x, 6, width, 28)
    }

    fn bounds(motion: &IndicatorMotion, time: f64) -> Span {
        let left = motion.sample(time, |s| s.left).0;
        let right = motion.sample(time, |s| s.right).0;
        let center = motion.sample(time, Span::center).0;
        assert!((center - left.midpoint(right)).abs() < 1e-8);
        Span { left, right }
    }

    #[test]
    fn tenth_to_first_crosses_the_row_bounces_once_and_lands_exactly() {
        let first = button(66, 34);
        let tenth = button(426, 34);
        let slide = IndicatorMotion::new(tenth, first, 1.0);
        assert_eq!(bounds(&slide, 0.0), tenth.into());
        assert!((0.23..=0.25).contains(&slide.duration()));
        assert!((375.0..395.0).contains(&bounds(&slide, 0.016).left));
        assert!((200.0..220.0).contains(&bounds(&slide, 0.050).left));
        let mut previous = f64::INFINITY;
        for ms in 0..=240 {
            let span = bounds(&slide, ms as f64 / 1000.0);
            assert!((span.right - span.left - 34.0).abs() < 1e-8);
            assert!(if ms <= 160 { span.left <= previous } else { span.left >= previous });
            previous = span.left;
        }
        assert_eq!(bounds(&slide, 0.160).left, 63.0);
        for time in [slide.duration(), 10.0, f64::INFINITY, f64::NAN] {
            assert_eq!(bounds(&slide, time), first.into());
            assert_eq!(slide.sample(time, Span::center).1, 0.0);
        }
        let step = IndicatorMotion::new(first, button(106, 34), 1.0);
        assert!((0.19..0.21).contains(&step.duration()));
        assert!((108.0..109.0).contains(&bounds(&step, step.peak).left));
    }

    #[test]
    fn interrupted_slides_preserve_both_edges_and_carry_forward_velocity() {
        let slide = IndicatorMotion::new(button(10, 34), button(90, 34), 1.0);
        let time = 0.025;
        let next = slide.retarget(time, button(370, 34), 1.0);
        assert_eq!(bounds(&slide, time), bounds(&next, 0.0));
        let velocity = slide.sample(time, Span::center).1;
        assert!(velocity > 0.0);
        assert!((next.sample(0.0, Span::center).1 - velocity).abs() < 1e-8);
        let reverse = next.retarget(0.051, button(10, 90), 1.0);
        let start = bounds(&next, 0.051);
        assert_eq!(bounds(&reverse, 0.0), start);
        assert!(bounds(&reverse, 0.016).left < start.left);
        assert_eq!(bounds(&reverse, reverse.duration()), button(10, 90).into());
    }

    #[test]
    fn timing_is_dpi_independent_and_reflow_preserves_the_deadline() {
        let mut slide = IndicatorMotion::new(button(180, 40), button(0, 32), 1.0);
        let duration = slide.duration();
        for scale in [1.25, 1.5, 2.0, 4.0] {
            let scaled = IndicatorMotion::new(
                button((180.0 * scale) as i32, (40.0 * scale) as i32),
                button(0, (32.0 * scale) as i32),
                scale,
            );
            assert_eq!(scaled.duration(), duration);
            for time in [0.0, 0.016, 0.083, slide.peak, 0.19, duration] {
                let x = bounds(&slide, time);
                let y = bounds(&scaled, time);
                assert!((x.left * scale - y.left).abs() < 1e-8);
                assert!((x.right * scale - y.right).abs() < 1e-8);
            }
        }
        let target = button(0, 100);
        slide.reflow(220, 880, target, 1.0);
        assert_eq!(slide.duration(), duration);
        assert_eq!(bounds(&slide, 0.0), button(720, 160).into());
        let peak = bounds(&slide, slide.peak);
        assert!(peak.left >= -3.0 && peak.left < 0.0);
        assert!((peak.right - 97.0).abs() < 1e-8);
        assert_eq!(bounds(&slide, duration), target.into());
    }

    #[test]
    fn compositor_segments_join_at_matching_positions_and_velocities() {
        let slide = IndicatorMotion::new(button(42, 33), button(970, 99), 1.25).retarget(
            0.034,
            button(7, 42),
            1.25,
        );
        for project in [Span::center, |s: Span| s.left, |s: Span| s.right] {
            let mut segments = slide.cubics(project).peekable();
            while let Some(segment) = segments.next() {
                let (end, position, velocity) = match segments.peek() {
                    Some(next) => (next.begin, next.coefficients[0], next.coefficients[1]),
                    None => (slide.duration(), project(slide.target), 0.0),
                };
                let dt = end - segment.begin;
                assert!(dt > 0.0);
                // DirectComposition consumes single-precision coefficients.
                let [a, b, c, d] = segment.coefficients.map(|n| f64::from(n as f32));
                assert!((a + dt * (b + dt * (c + dt * d)) - position).abs() < 0.001);
                assert!((b + dt * (2.0 * c + 3.0 * dt * d) - velocity).abs() < 0.01);
            }
        }
    }

    #[test]
    fn dense_bursts_stay_bounded_at_variable_widths_and_refresh_rates() {
        let buttons =
            [button(0, 1), button(2, 34), button(42, 270), button(318, 41), button(4096, 2)];
        let mut slide = IndicatorMotion::new(buttons[0], buttons[4], 1.0);
        for i in 0..10_000 {
            let time = [0.0, 0.001, 1.0 / 240.0, 1.0 / 144.0, 1.0 / 60.0, 0.081, 0.15, 0.5][i % 8];
            let to = buttons[(i * 3) % buttons.len()];
            let start = bounds(&slide, time);
            slide = slide.retarget(time, to, 1.0);
            assert_eq!(bounds(&slide, 0.0), start);
            assert_eq!(bounds(&slide, slide.duration()), to.into());
            for t in [0.001, 0.005, 0.033, 0.1, slide.peak, 0.20] {
                let span = bounds(&slide, t);
                assert!(span.left >= -4.0 && span.right <= 4102.0 && span.left < span.right);
            }
        }
        let narrow = IndicatorMotion::launch(
            button(0, 1).into(),
            button(0, 1441).into(),
            -1000.0,
            4.0,
            None,
        );
        for ms in 0..=16 {
            let span = bounds(&narrow, f64::from(ms) / 1000.0);
            assert!(span.left < span.right);
        }
    }
}
