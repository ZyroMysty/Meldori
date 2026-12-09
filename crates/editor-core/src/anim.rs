//! Animierbare Parameter mit Keyframes.
//!
//! Keyframe-Zeiten sind **Quellzeiten** des Clips. So bleibt eine Animation am Bildinhalt
//! „kleben“, wenn der Clip getrimmt wird. Die Übergangsart eines Keyframes gilt für den
//! Abschnitt bis zum nächsten Keyframe.

use crate::time::Time;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// Wert bleibt bis zum nächsten Keyframe stehen.
    Hold,
}

impl Easing {
    pub fn apply(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Easing::Linear => x,
            Easing::EaseIn => x * x * x,
            Easing::EaseOut => 1.0 - (1.0 - x).powi(3),
            Easing::EaseInOut => {
                if x < 0.5 { 4.0 * x * x * x } else { 1.0 - (-2.0 * x + 2.0).powi(3) / 2.0 }
            }
            Easing::Hold => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
    pub time: Time,
    pub value: f64,
    #[serde(default)]
    pub easing: Easing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Param {
    /// Wert ohne Keyframes.
    pub value: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<Keyframe>,
}

impl Param {
    pub const fn constant(value: f64) -> Self {
        Self { value, keyframes: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keyframes.is_empty()
    }

    /// Wert zum (Quell-)Zeitpunkt `t`.
    pub fn at(&self, t: Time) -> f64 {
        let k = &self.keyframes;
        match k.iter().position(|kf| kf.time > t) {
            None => k.last().map_or(self.value, |kf| kf.value),
            Some(0) => k[0].value,
            Some(i) => {
                let (a, b) = (&k[i - 1], &k[i]);
                let x = (t - a.time).0 as f64 / (b.time - a.time).0 as f64;
                a.value + (b.value - a.value) * a.easing.apply(x)
            }
        }
    }

    /// Setzt oder ersetzt einen Keyframe. Keyframes näher als `tolerance` gelten als derselbe.
    pub fn set_keyframe(&mut self, time: Time, value: f64, tolerance: Time) {
        if let Some(kf) = self.keyframes.iter_mut().find(|k| (k.time - time).0.abs() <= tolerance.0) {
            kf.value = value;
            return;
        }
        let easing = self.keyframes.iter().rev().find(|k| k.time < time).map_or(Easing::Linear, |k| k.easing);
        self.keyframes.push(Keyframe { time, value, easing });
        self.keyframes.sort_by_key(|k| k.time);
    }

    /// Entfernt den Keyframe bei `time`. Ohne Keyframes bleibt der Wert von dort konstant.
    /// Verlauf ab dem Keyframe bei `time` (bis zum nächsten) ändern.
    pub fn set_easing(&mut self, time: Time, easing: Easing, tolerance: Time) -> bool {
        match self.keyframes.iter_mut().find(|k| (k.time - time).0.abs() <= tolerance.0) {
            Some(kf) => {
                kf.easing = easing;
                true
            }
            None => false,
        }
    }

    pub fn remove_keyframe(&mut self, time: Time, tolerance: Time) -> bool {
        let before = self.at(time);
        let len = self.keyframes.len();
        self.keyframes.retain(|k| (k.time - time).0.abs() > tolerance.0);
        if self.keyframes.is_empty() {
            self.value = before;
        }
        self.keyframes.len() != len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: f64) -> Time {
        Time::from_seconds_f64(x)
    }

    fn animated() -> Param {
        let mut p = Param::constant(0.0);
        p.set_keyframe(s(1.0), 10.0, Time(0));
        p.set_keyframe(s(3.0), 30.0, Time(0));
        p
    }

    #[test]
    fn constant_without_keyframes() {
        assert_eq!(Param::constant(4.0).at(s(100.0)), 4.0);
    }

    #[test]
    fn linear_interpolation_and_holds_at_ends() {
        let p = animated();
        assert_eq!(p.at(s(0.0)), 10.0, "vor dem ersten Keyframe");
        assert_eq!(p.at(s(2.0)), 20.0);
        assert_eq!(p.at(s(5.0)), 30.0, "nach dem letzten Keyframe");
    }

    #[test]
    fn easing_shapes() {
        assert_eq!(Easing::EaseInOut.apply(0.5), 0.5);
        assert!(Easing::EaseIn.apply(0.5) < 0.5);
        assert!(Easing::EaseOut.apply(0.5) > 0.5);
        let mut p = animated();
        p.keyframes[0].easing = Easing::Hold;
        assert_eq!(p.at(s(2.9)), 10.0);
    }

    #[test]
    fn set_replaces_nearby_keyframe() {
        let mut p = animated();
        p.set_keyframe(s(1.01), 12.0, s(0.02));
        assert_eq!(p.keyframes.len(), 2);
        assert_eq!(p.at(s(1.0)), 12.0);
    }

    #[test]
    fn removing_last_keyframe_keeps_value() {
        let mut p = animated();
        assert!(p.remove_keyframe(s(1.0), Time(0)));
        assert!(p.remove_keyframe(s(3.0), Time(0)));
        assert!(!p.is_animated());
        assert_eq!(p.value, 30.0);
    }
}
