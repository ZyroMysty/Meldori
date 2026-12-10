//! Zeitrechnung in Ticks („Flicks“): 705 600 000 Ticks pro Sekunde.
//!
//! Diese Zahl ist durch alle üblichen Bildraten (24, 25, 30, 48, 50, 60 sowie die
//! NTSC-Raten 24000/1001, 30000/1001, 60000/1001) und Abtastraten (44 100, 48 000, 96 000)
//! teilbar. Dadurch entstehen bei der Umrechnung keine Rundungsfehler.

use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

/// Ticks pro Sekunde.
pub const TICKS_PER_SECOND: i64 = 705_600_000;

/// Ein Zeitpunkt oder eine Dauer in Ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub fn is_zero(&self) -> bool {
        self.0 == 0
    }

    pub const ZERO: Time = Time(0);

    pub fn from_seconds_f64(seconds: f64) -> Self {
        Time((seconds * TICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn as_seconds_f64(self) -> f64 {
        self.0 as f64 / TICKS_PER_SECOND as f64
    }

    /// Wandelt einen Wert in einer Zeitbasis `num/den` Sekunden um (z. B. FFmpeg-`time_base`).
    /// Rechnet mit i128, damit nichts überläuft.
    pub fn from_timebase(value: i64, num: i32, den: i32) -> Self {
        let ticks = value as i128 * num as i128 * TICKS_PER_SECOND as i128 / den as i128;
        Time(ticks as i64)
    }
}

impl Add for Time {
    type Output = Time;
    fn add(self, rhs: Time) -> Time {
        Time(self.0 + rhs.0)
    }
}

impl Sub for Time {
    type Output = Time;
    fn sub(self, rhs: Time) -> Time {
        Time(self.0 - rhs.0)
    }
}

/// Bildrate als Bruch, z. B. 30000/1001 für 29,97 fps. Nie als Float speichern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const fn new(num: u32, den: u32) -> Self {
        Self { num, den }
    }

    /// Dauer eines Bildes in Ticks. `None`, wenn die Rate nicht ohne Rest aufgeht.
    pub fn frame_duration(self) -> Option<Time> {
        let n = TICKS_PER_SECOND * self.den as i64;
        (n % self.num as i64 == 0).then(|| Time(n / self.num as i64))
    }

    /// Startzeit des Bildes Nummer `frame`.
    pub fn frame_to_time(self, frame: i64) -> Time {
        let ticks = frame as i128 * TICKS_PER_SECOND as i128 * self.den as i128 / self.num as i128;
        Time(ticks as i64)
    }

    /// Nummer des Bildes, das zum Zeitpunkt `t` zu sehen ist (abgerundet).
    pub fn time_to_frame(self, t: Time) -> i64 {
        let n = t.0 as i128 * self.num as i128;
        let d = TICKS_PER_SECOND as i128 * self.den as i128;
        n.div_euclid(d) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [FrameRate; 9] = [
        FrameRate::new(24000, 1001),
        FrameRate::new(24, 1),
        FrameRate::new(25, 1),
        FrameRate::new(30000, 1001),
        FrameRate::new(30, 1),
        FrameRate::new(48, 1),
        FrameRate::new(50, 1),
        FrameRate::new(60000, 1001),
        FrameRate::new(60, 1),
    ];

    #[test]
    fn common_frame_rates_divide_evenly() {
        for rate in RATES {
            assert!(rate.frame_duration().is_some(), "{rate:?} geht nicht auf");
        }
    }

    #[test]
    fn common_sample_rates_divide_evenly() {
        for sr in [44_100, 48_000, 96_000] {
            assert_eq!(TICKS_PER_SECOND % sr, 0, "{sr} Hz geht nicht auf");
        }
    }

    #[test]
    fn frame_roundtrip_is_exact() {
        for rate in RATES {
            for frame in [0, 1, 2, 1000, 107_892, 10_000_000] {
                let t = rate.frame_to_time(frame);
                assert_eq!(rate.time_to_frame(t), frame, "{rate:?} Bild {frame}");
            }
        }
    }

    #[test]
    fn time_inside_frame_maps_to_that_frame() {
        let rate = FrameRate::new(30000, 1001);
        let start = rate.frame_to_time(42);
        let dur = rate.frame_duration().unwrap();
        assert_eq!(rate.time_to_frame(start + Time(dur.0 - 1)), 42);
        assert_eq!(rate.time_to_frame(start + dur), 43);
    }

    #[test]
    fn negative_time_rounds_down() {
        let rate = FrameRate::new(25, 1);
        assert_eq!(rate.time_to_frame(Time(-1)), -1);
    }

    #[test]
    fn timebase_conversion() {
        // 90-kHz-Zeitbasis (MPEG-TS): 90 000 = 1 Sekunde
        assert_eq!(Time::from_timebase(90_000, 1, 90_000), Time(TICKS_PER_SECOND));
        // 1/1000 (Millisekunden)
        assert_eq!(Time::from_timebase(1500, 1, 1000).as_seconds_f64(), 1.5);
    }

    #[test]
    fn serializes_as_plain_number() {
        assert_eq!(serde_json::to_string(&Time(5)).unwrap(), "5");
    }
}
