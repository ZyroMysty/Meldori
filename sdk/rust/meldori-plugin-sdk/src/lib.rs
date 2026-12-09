//! Meldori-Plugins in Rust schreiben (WebAssembly, API 1).
//!
//! ```ignore
//! use meldori_plugin_sdk::{AudioEffect, audio_effect};
//!
//! struct Gain;
//! impl AudioEffect for Gain {
//!     fn new(_sample_rate: u32, _channels: usize) -> Self { Gain }
//!     fn process(&mut self, buf: &mut [f32], _channels: usize, params: &[f32]) {
//!         for s in buf { *s *= params[0]; }
//!     }
//! }
//! audio_effect!(Gain);
//! ```
//!
//! Bauen: `cargo build --release --target wasm32-unknown-unknown` (Crate-Typ `cdylib`).
//! Das Makro erzeugt die Exporte, die Meldori erwartet (siehe `sdk/docs/wasm.md`).

#[doc(hidden)]
pub use std::vec::Vec as __Vec;

/// Höchstzahl an Parameterwerten (32 Parameter × bis zu 4 Komponenten).
pub const MAX_PARAM_VALUES: usize = 128;

/// Ein Audio-Effekt. Meldori legt pro Clip-Effekt eine eigene Instanz an.
pub trait AudioEffect {
    /// Wird einmal aufgerufen, bevor Audio kommt.
    fn new(sample_rate: u32, channels: usize) -> Self
    where
        Self: Sized;
    /// Bearbeitet `buf` an Ort und Stelle: verschränkte Samples (L R L R …) zwischen −1 und 1.
    /// `params` enthält die Werte in der Reihenfolge aus `manifest.json` (Farben 4, Punkte 2 Werte).
    fn process(&mut self, buf: &mut [f32], channels: usize, params: &[f32]);
    /// Zustand löschen, z. B. Nachhall nach einem Sprung in der Timeline.
    fn reset(&mut self) {}
}

/// Ein Bild-Generator.
pub trait Generator {
    fn new() -> Self
    where
        Self: Sized;
    /// Füllt `pixels` (RGBA8, `width * height * 4` Bytes, Zeile für Zeile von oben).
    /// `time` = Sekunden ab Clip-Anfang.
    fn render(&mut self, pixels: &mut [u8], width: usize, height: usize, time: f32, params: &[f32]);
}

/// Kleiner Zufallsgenerator ohne Abhängigkeiten (für Rauschen, Sterne, Partikel).
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Zufallszahl 0–1 aus einem Startwert.
pub fn random(seed: u32) -> f32 {
    (hash(seed) >> 8) as f32 / (1u32 << 24) as f32
}

/// Dezibel → Faktor.
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Faktor → Dezibel.
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

/// Erzeugt die WASM-Exporte für einen [`AudioEffect`].
#[macro_export]
macro_rules! audio_effect {
    ($t:ty) => {
        static mut __STATE: Option<$t> = None;
        static mut __PARAMS: [f32; $crate::MAX_PARAM_VALUES] = [0.0; $crate::MAX_PARAM_VALUES];
        static mut __BUF: $crate::__Vec<f32> = $crate::__Vec::new();
        static mut __CHANNELS: usize = 2;

        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_init(sample_rate: i32, channels: i32, max_frames: i32) -> i32 {
            unsafe {
                let ch = channels.max(1) as usize;
                *core::ptr::addr_of_mut!(__CHANNELS) = ch;
                let buf = &mut *core::ptr::addr_of_mut!(__BUF);
                buf.clear();
                buf.resize(ch * max_frames.max(1) as usize, 0.0);
                *core::ptr::addr_of_mut!(__STATE) = Some(<$t as $crate::AudioEffect>::new(sample_rate as u32, ch));
            }
            0
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_params() -> i32 {
            core::ptr::addr_of_mut!(__PARAMS) as i32
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_buffer() -> i32 {
            unsafe { (*core::ptr::addr_of_mut!(__BUF)).as_mut_ptr() as i32 }
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_process(frames: i32) {
            unsafe {
                let ch = *core::ptr::addr_of!(__CHANNELS);
                let buf = &mut *core::ptr::addr_of_mut!(__BUF);
                let n = (frames.max(0) as usize * ch).min(buf.len());
                if let Some(s) = (*core::ptr::addr_of_mut!(__STATE)).as_mut() {
                    $crate::AudioEffect::process(s, &mut buf[..n], ch, &*core::ptr::addr_of!(__PARAMS));
                }
            }
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_reset() {
            unsafe {
                if let Some(s) = (*core::ptr::addr_of_mut!(__STATE)).as_mut() {
                    $crate::AudioEffect::reset(s);
                }
            }
        }
    };
}

/// Erzeugt die WASM-Exporte für einen [`Generator`].
#[macro_export]
macro_rules! generator {
    ($t:ty) => {
        static mut __STATE: Option<$t> = None;
        static mut __PARAMS: [f32; $crate::MAX_PARAM_VALUES] = [0.0; $crate::MAX_PARAM_VALUES];
        static mut __PIXELS: $crate::__Vec<u8> = $crate::__Vec::new();

        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_params() -> i32 {
            core::ptr::addr_of_mut!(__PARAMS) as i32
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn meldori_render(width: i32, height: i32, time: f32) -> i32 {
            unsafe {
                let (w, h) = (width.max(1) as usize, height.max(1) as usize);
                let px = &mut *core::ptr::addr_of_mut!(__PIXELS);
                if px.len() < w * h * 4 {
                    px.resize(w * h * 4, 0);
                }
                let state = &mut *core::ptr::addr_of_mut!(__STATE);
                let s = state.get_or_insert_with(<$t as $crate::Generator>::new);
                $crate::Generator::render(s, &mut px[..w * h * 4], w, h, time, &*core::ptr::addr_of!(__PARAMS));
                px.as_mut_ptr() as i32
            }
        }
    };
}
