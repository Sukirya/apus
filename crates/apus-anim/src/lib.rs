#![forbid(unsafe_code)]

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimProp {
    Opacity,
    Background,
    Color,
}

#[derive(Clone, Copy, Debug)]
enum Track {
    Scalar(Tween),
    Color(ColorTween),
}

#[derive(Default, Debug)]
pub struct Animator {
    tracks: BTreeMap<(u32, AnimProp), Track>,
}

impl Animator {
    pub fn is_active(&self) -> bool {
        !self.tracks.is_empty()
    }

    pub fn animate_scalar(
        &mut self,
        node: u32,
        prop: AnimProp,
        from: f32,
        to: f32,
        duration_ms: f32,
        easing: Easing,
    ) {
        self.tracks
            .insert((node, prop), Track::Scalar(Tween::new(from, to, duration_ms, easing)));
    }

    pub fn animate_color(
        &mut self,
        node: u32,
        prop: AnimProp,
        from: [u8; 4],
        to: [u8; 4],
        duration_ms: f32,
        easing: Easing,
    ) {
        self.tracks.insert(
            (node, prop),
            Track::Color(ColorTween::new(from, to, duration_ms, easing)),
        );
    }

    pub fn scalar(&self, node: u32, prop: AnimProp) -> Option<f32> {
        match self.tracks.get(&(node, prop)) {
            Some(Track::Scalar(t)) => Some(t.value()),
            _ => None,
        }
    }

    pub fn color(&self, node: u32, prop: AnimProp) -> Option<[u8; 4]> {
        match self.tracks.get(&(node, prop)) {
            Some(Track::Color(t)) => Some(t.value()),
            _ => None,
        }
    }

    pub fn remove_node(&mut self, node: u32) {
        self.tracks.retain(|&(n, _), _| n != node);
    }

    pub fn tick(&mut self, dt_ms: f32) -> bool {
        if self.tracks.is_empty() {
            return false;
        }
        self.tracks.retain(|_, track| match track {
            Track::Scalar(t) => {
                t.advance(dt_ms);
                !t.is_finished()
            }
            Track::Color(t) => {
                t.advance(dt_ms);
                !t.is_finished()
            }
        });
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(f32, f32, f32, f32),
}

impl Easing {
    pub fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Easing::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            Easing::CubicBezier(x1, y1, x2, y2) => sample_cubic_bezier(x1, y1, x2, y2, t),
        }
    }
}

fn sample_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let mut u = x;
    for _ in 0..5 {
        let inv = 1.0 - u;
        let bx = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        let dbx = 3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2);
        if dbx.abs() < 1e-6 {
            break;
        }
        u = (u - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn lerp_color(from: [u8; 4], to: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        lerp_f32(from[0] as f32, to[0] as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(from[1] as f32, to[1] as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(from[2] as f32, to[2] as f32, t).round().clamp(0.0, 255.0) as u8,
        lerp_f32(from[3] as f32, to[3] as f32, t).round().clamp(0.0, 255.0) as u8,
    ]
}

#[derive(Clone, Copy, Debug)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub duration_ms: f32,
    pub delay_ms: f32,
    pub elapsed_ms: f32,
    pub easing: Easing,
}

impl Tween {
    pub fn new(from: f32, to: f32, duration_ms: f32, easing: Easing) -> Self {
        Self {
            from,
            to,
            duration_ms: duration_ms.max(0.0),
            delay_ms: 0.0,
            elapsed_ms: 0.0,
            easing,
        }
    }

    pub fn progress(&self) -> f32 {
        let active = (self.elapsed_ms - self.delay_ms).max(0.0);
        if self.duration_ms <= 0.0 {
            1.0
        } else {
            (active / self.duration_ms).clamp(0.0, 1.0)
        }
    }

    pub fn value(&self) -> f32 {
        lerp_f32(self.from, self.to, self.easing.sample(self.progress()))
    }

    pub fn advance(&mut self, dt_ms: f32) -> f32 {
        self.elapsed_ms += dt_ms.max(0.0);
        self.value()
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed_ms >= self.delay_ms + self.duration_ms
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ColorTween {
    pub from: [u8; 4],
    pub to: [u8; 4],
    pub duration_ms: f32,
    pub elapsed_ms: f32,
    pub easing: Easing,
}

impl ColorTween {
    pub fn new(from: [u8; 4], to: [u8; 4], duration_ms: f32, easing: Easing) -> Self {
        Self {
            from,
            to,
            duration_ms: duration_ms.max(0.0),
            elapsed_ms: 0.0,
            easing,
        }
    }

    pub fn value(&self) -> [u8; 4] {
        let t = if self.duration_ms <= 0.0 {
            1.0
        } else {
            (self.elapsed_ms / self.duration_ms).clamp(0.0, 1.0)
        };
        lerp_color(self.from, self.to, self.easing.sample(t))
    }

    pub fn advance(&mut self, dt_ms: f32) -> [u8; 4] {
        self.elapsed_ms += dt_ms.max(0.0);
        self.value()
    }

    pub fn is_finished(&self) -> bool {
        self.elapsed_ms >= self.duration_ms
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub precision: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness: stiffness.max(1.0),
            damping: damping.max(0.1),
            mass: 1.0,
            precision: 0.001,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= self.precision && self.velocity.abs() <= self.precision
    }

    pub fn step(&mut self, dt_ms: f32) -> f32 {
        let mut rem_s = (dt_ms.max(0.0) * 0.001).min(0.1);
        const MAX_SUBSTEP: f32 = 0.004;
        while rem_s > 0.0 {
            let h = rem_s.min(MAX_SUBSTEP);
            let force = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += (force / self.mass) * h;
            self.value += self.velocity * h;
            rem_s -= h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tween_and_cubic_bezier_endpoints_and_completion() {
        let mut tw = Tween::new(0.0, 100.0, 200.0, Easing::EaseOut);
        assert_eq!(tw.value(), 0.0);
        let mid = tw.advance(100.0);
        assert!(mid > 50.0 && mid < 100.0);
        assert!(!tw.is_finished());
        assert_eq!(tw.advance(100.0), 100.0);
        assert!(tw.is_finished());

        let cb = Easing::CubicBezier(0.25, 0.1, 0.25, 1.0);
        assert_eq!(cb.sample(0.0), 0.0);
        assert!((cb.sample(1.0) - 1.0).abs() < 1e-4);
        assert!(cb.sample(0.5) > 0.5);
    }

    #[test]
    fn spring_converges_to_target() {
        let mut s = Spring::new(0.0, 200.0, 24.0);
        s.set_target(1.0);
        for _ in 0..120 {
            s.step(16.0);
        }
        assert!(s.is_settled());
        assert_eq!(s.value, 1.0);
    }

    #[test]
    fn color_tween_interpolates_rgba() {
        let mut ct = ColorTween::new([0, 0, 0, 255], [100, 200, 50, 255], 100.0, Easing::Linear);
        assert_eq!(ct.advance(50.0), [50, 100, 25, 255]);
        assert_eq!(ct.advance(50.0), [100, 200, 50, 255]);
        assert!(ct.is_finished());
    }
}
