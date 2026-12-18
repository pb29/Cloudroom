//! CSS transition을 흉내 내는 값 전환. 시각은 밖에서 받아 테스트할 수 있게 한다.
use std::time::{Duration, Instant};

/// CSS cubic-bezier(x1, y1, x2, y2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Easing(pub f32, pub f32, pub f32, pub f32);

impl Easing {
    /// CSS `ease`.
    pub const EASE: Self = Self(0.25, 0.1, 0.25, 1.0);

    /// 진행도 x(0..1)에서 곡선의 y를 구한다.
    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let curve = |a: f32, b: f32, t: f32| 3.0 * a * (1.0 - t).powi(2) * t + 3.0 * b * (1.0 - t) * t * t + t * t * t;
        // x(t)는 단조 증가라 이분법으로 t를 찾는다.
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if curve(self.0, self.2, mid) < x { lo = mid } else { hi = mid }
        }
        curve(self.1, self.3, (lo + hi) / 2.0)
    }
}

/// 값 하나의 전환. 목표가 바뀌면 지금 값에서 다시 출발하고 전체 시간을 쓴다.
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
    easing: Easing,
}

impl Transition {
    /// 멈춰 있는 상태로 만든다.
    pub fn new(value: f32, ms: u64, easing: Easing) -> Self {
        Self { from: value, to: value, start: None, duration: Duration::from_millis(ms), easing }
    }

    /// 목표 값.
    pub fn target(&self) -> f32 {
        self.to
    }

    /// 새 목표로 전환을 시작한다. 목표가 같으면 아무것도 하지 않고 false를 돌려준다.
    pub fn set(&mut self, target: f32, now: Instant) -> bool {
        if target == self.to {
            return false;
        }
        self.from = self.value(now);
        self.to = target;
        self.start = Some(now);
        true
    }

    /// 시간과 곡선까지 새로 정해 지금 값에서 출발한다. 나타날 때와 사라질 때가 다른 전환에 쓴다.
    pub fn retarget(&mut self, target: f32, ms: u64, easing: Easing, now: Instant) {
        if target != self.to {
            *self = Self::new(self.value(now), ms, easing);
            self.set(target, now);
        }
    }

    /// 전환 없이 값을 바로 바꾼다.
    pub fn jump(&mut self, value: f32) {
        (self.from, self.to, self.start) = (value, value, None);
    }

    /// 지금 값.
    pub fn value(&self, now: Instant) -> f32 {
        let Some(start) = self.start else { return self.to };
        if self.duration.is_zero() {
            return self.to;
        }
        let t = now.saturating_duration_since(start).as_secs_f32() / self.duration.as_secs_f32();
        if t >= 1.0 { self.to } else { self.from + (self.to - self.from) * self.easing.at(t) }
    }

    /// 아직 움직이는 중인지. 참이면 다음 프레임을 요청해야 한다.
    pub fn running(&self, now: Instant) -> bool {
        self.start.is_some_and(|start| now.saturating_duration_since(start) < self.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: Easing = Easing(0.0, 0.0, 1.0, 1.0);
    /// CSS `ease-in-out`.
    const EASE_IN_OUT: Easing = Easing(0.42, 0.0, 0.58, 1.0);

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn easing_endpoints_and_known_points() {
        near(Easing::EASE.at(0.0), 0.0);
        near(Easing::EASE.at(1.0), 1.0);
        near(LINEAR.at(0.3), 0.3);
        // 브라우저의 ease 곡선에서 x=0.5일 때 값.
        near(Easing::EASE.at(0.5), 0.8024);
        near(EASE_IN_OUT.at(0.5), 0.5);
    }

    #[test]
    fn transition_runs_and_settles() {
        let t0 = Instant::now();
        let mut t = Transition::new(1.0, 100, LINEAR);
        assert!(!t.running(t0));
        assert!(t.set(2.0, t0));
        assert!(!t.set(2.0, t0));
        near(t.value(t0 + Duration::from_millis(50)), 1.5);
        assert!(t.running(t0 + Duration::from_millis(99)));
        assert!(!t.running(t0 + Duration::from_millis(100)));
        near(t.value(t0 + Duration::from_millis(500)), 2.0);
    }

    #[test]
    fn reversal_starts_from_current_value() {
        let t0 = Instant::now();
        let mut t = Transition::new(1.0, 100, LINEAR);
        t.set(2.0, t0);
        let mid = t0 + Duration::from_millis(40);
        t.set(1.0, mid);
        near(t.value(mid), 1.4);
        // 되돌아갈 때도 전체 시간을 쓴다.
        near(t.value(mid + Duration::from_millis(50)), 1.2);
        near(t.value(mid + Duration::from_millis(100)), 1.0);
    }
}
