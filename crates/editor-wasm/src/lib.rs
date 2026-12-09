//! WebAssembly-Plugins in einer Sandbox (wasmtime).
//!
//! Die Schnittstelle (API 1) ist absichtlich klein: ein Modul **importiert nichts** – es kann also
//! weder Dateien noch Netzwerk noch sonst etwas vom Host erreichen – und exportiert nur Funktionen,
//! die mit Zahlen und seinem eigenen Speicher arbeiten. Daten (Audio, Parameter, Pixel) liegen im
//! Speicher des Moduls; der Host schreibt und liest dort.
//!
//! Audio-Effekt:
//! ```text
//! memory
//! meldori_init(sample_rate: i32, channels: i32, max_frames: i32) -> i32   0 = ok
//! meldori_params() -> i32           Zeiger auf f32[Anzahl Parameterwerte]
//! meldori_buffer() -> i32           Zeiger auf f32[max_frames * channels], verschränkt (L R L R …)
//! meldori_process(frames: i32)      bearbeitet den Puffer an Ort und Stelle
//! meldori_reset()                   Zustand löschen (nach Springen in der Timeline)
//! ```
//! Generator:
//! ```text
//! memory
//! meldori_params() -> i32
//! meldori_render(width: i32, height: i32, time: f32) -> i32   Zeiger auf RGBA8[width * height * 4]
//! ```
//!
//! Grenzen: Speicher pro Instanz, Zeitlimit pro Aufruf (Epoch-Unterbrechung). Eine Endlosschleife
//! im Plugin wird nach dem Zeitlimit abgebrochen und meldet [`WasmError::Timeout`].

use std::sync::OnceLock;
use std::time::Duration;
use wasmtime::{Config, Engine, ExternType, Instance, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, TypedFunc, ValType};

/// Takt der Zeitmessung.
const TICK: Duration = Duration::from_millis(5);
pub const MAX_WASM_SIZE: u64 = 8 * 1024 * 1024;
pub const AUDIO_MEMORY: usize = 64 * 1024 * 1024;
pub const GENERATOR_MEMORY: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum WasmError {
    #[error("WASM-Modul ungültig: {0}")]
    Invalid(String),
    #[error("Plugin hat das Zeitlimit überschritten und wurde abgebrochen")]
    Timeout,
    #[error("Plugin abgestürzt: {0}")]
    Trap(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    AudioEffect,
    Generator,
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut c = Config::new();
        c.epoch_interruption(true);
        let engine = Engine::new(&c).expect("wasmtime-Konfiguration");
        // Uhr für die Zeitlimits: zählt die Epoche aller Instanzen hoch.
        let e = engine.clone();
        std::thread::Builder::new()
            .name("wasm-uhr".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    e.increment_epoch();
                }
            })
            .expect("Thread");
        engine
    })
}

fn ticks(limit: Duration) -> u64 {
    (limit.as_millis() / TICK.as_millis()).max(2) as u64
}

/// Geprüftes, übersetztes Modul (billig zu klonen).
#[derive(Clone)]
pub struct WasmModule {
    module: Module,
    kind: Kind,
}

impl std::fmt::Debug for WasmModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WasmModule({:?})", self.kind)
    }
}

impl WasmModule {
    /// Übersetzt und prüft ein Modul: keine Importe, alle nötigen Exporte mit passender Signatur.
    pub fn compile(bytes: &[u8], kind: Kind) -> Result<Self, WasmError> {
        if bytes.len() as u64 > MAX_WASM_SIZE {
            return Err(WasmError::Invalid("Datei ist zu groß (max. 8 MB)".into()));
        }
        let module = Module::new(engine(), bytes).map_err(|e| WasmError::Invalid(format!("{e:#}")))?;
        if let Some(i) = module.imports().next() {
            return Err(WasmError::Invalid(format!("Importe sind nicht erlaubt ({}::{})", i.module(), i.name())));
        }
        use ValType::{F32, I32};
        let required: &[(&str, &[ValType], &[ValType])] = match kind {
            Kind::AudioEffect => &[
                ("meldori_init", &[I32, I32, I32], &[I32]),
                ("meldori_params", &[], &[I32]),
                ("meldori_buffer", &[], &[I32]),
                ("meldori_process", &[I32], &[]),
                ("meldori_reset", &[], &[]),
            ],
            Kind::Generator => &[("meldori_params", &[], &[I32]), ("meldori_render", &[I32, I32, F32], &[I32])],
        };
        if !matches!(module.get_export("memory"), Some(ExternType::Memory(_))) {
            return Err(WasmError::Invalid("Export `memory` fehlt".into()));
        }
        for (name, params, results) in required {
            let Some(ExternType::Func(f)) = module.get_export(name) else {
                return Err(WasmError::Invalid(format!("Export `{name}` fehlt")));
            };
            let same = |a: &mut dyn ExactSizeIterator<Item = ValType>, b: &[ValType]| a.len() == b.len() && a.zip(b).all(|(x, y)| ValType::eq(&x, y));
            if !same(&mut f.params(), params) || !same(&mut f.results(), results) {
                return Err(WasmError::Invalid(format!("`{name}` hat die falsche Signatur")));
            }
        }
        Ok(Self { module, kind })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }
}

struct Limits(StoreLimits);

struct Sandbox {
    store: Store<Limits>,
    memory: Memory,
    params_ptr: Option<usize>,
}

impl Sandbox {
    fn new(m: &WasmModule, memory_limit: usize) -> Result<(Self, Instance), WasmError> {
        let limits = StoreLimitsBuilder::new().memory_size(memory_limit).instances(1).memories(1).tables(4).trap_on_grow_failure(true).build();
        let mut store = Store::new(engine(), Limits(limits));
        store.limiter(|l| &mut l.0);
        store.epoch_deadline_trap();
        store.set_epoch_deadline(ticks(Duration::from_secs(2)));
        let instance = Instance::new(&mut store, &m.module, &[]).map_err(map_err)?;
        let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| WasmError::Invalid("memory".into()))?;
        Ok((Self { store, memory, params_ptr: None }, instance))
    }

    fn func<P: wasmtime::WasmParams, R: wasmtime::WasmResults>(&mut self, i: &Instance, name: &str) -> TypedFunc<P, R> {
        i.get_typed_func(&mut self.store, name).expect("beim Übersetzen geprüft")
    }

    fn deadline(&mut self, limit: Duration) {
        self.store.set_epoch_deadline(ticks(limit));
    }

    /// Bereich im Modulspeicher, mit Grenzprüfung.
    fn range(&self, ptr: i32, len: usize) -> Result<std::ops::Range<usize>, WasmError> {
        let start = ptr as u32 as usize;
        let end = start.checked_add(len).ok_or_else(|| WasmError::Trap("Zeiger außerhalb des Speichers".into()))?;
        if end > self.memory.data_size(&self.store) {
            return Err(WasmError::Trap("Zeiger außerhalb des Speichers".into()));
        }
        Ok(start..end)
    }

    fn write_f32(&mut self, ptr: usize, values: &[f32]) -> Result<(), WasmError> {
        let r = self.range(ptr as i32, values.len() * 4)?;
        let mem = &mut self.memory.data_mut(&mut self.store)[r];
        for (chunk, v) in mem.chunks_exact_mut(4).zip(values) {
            chunk.copy_from_slice(&v.to_le_bytes());
        }
        Ok(())
    }

    fn set_params(&mut self, params: &[f32]) -> Result<(), WasmError> {
        if let Some(p) = self.params_ptr {
            self.write_f32(p, params)?;
        }
        Ok(())
    }
}

fn map_err(e: wasmtime::Error) -> WasmError {
    match e.downcast_ref::<Trap>() {
        Some(Trap::Interrupt) => WasmError::Timeout,
        Some(t) => WasmError::Trap(t.to_string()),
        None => WasmError::Trap(format!("{e:#}")),
    }
}

// ---------------------------------------------------------------- Audio

/// Eine laufende Instanz eines Audio-Effekts (hat Zustand, z. B. den Nachhall).
pub struct AudioEffect {
    sb: Sandbox,
    process: TypedFunc<i32, ()>,
    reset: TypedFunc<(), ()>,
    buffer: usize,
    channels: usize,
    max_frames: usize,
    limit: Duration,
}

impl AudioEffect {
    /// `limit`: Zeitlimit pro Block.
    pub fn new(m: &WasmModule, sample_rate: u32, channels: u32, max_frames: u32, param_count: usize, limit: Duration) -> Result<Self, WasmError> {
        let (mut sb, i) = Sandbox::new(m, AUDIO_MEMORY)?;
        let init = sb.func::<(i32, i32, i32), i32>(&i, "meldori_init");
        let code = init.call(&mut sb.store, (sample_rate as i32, channels as i32, max_frames as i32)).map_err(map_err)?;
        if code != 0 {
            return Err(WasmError::Trap(format!("meldori_init meldet Fehler {code}")));
        }
        let params = sb.func::<(), i32>(&i, "meldori_params").call(&mut sb.store, ()).map_err(map_err)?;
        let buffer = sb.func::<(), i32>(&i, "meldori_buffer").call(&mut sb.store, ()).map_err(map_err)?;
        // Zeiger gleich prüfen, damit später kein Fehler mitten in der Wiedergabe kommt
        sb.range(params, param_count * 4)?;
        sb.range(buffer, (max_frames * channels) as usize * 4)?;
        sb.params_ptr = Some(params as u32 as usize);
        Ok(Self {
            process: sb.func(&i, "meldori_process"),
            reset: sb.func(&i, "meldori_reset"),
            sb,
            buffer: buffer as u32 as usize,
            channels: channels as usize,
            max_frames: max_frames as usize,
            limit,
        })
    }

    /// Bearbeitet `samples` (verschränkt) an Ort und Stelle. Längere Puffer werden aufgeteilt.
    pub fn process(&mut self, samples: &mut [f32], params: &[f32]) -> Result<(), WasmError> {
        self.sb.set_params(params)?;
        for chunk in samples.chunks_mut(self.max_frames * self.channels) {
            self.sb.write_f32(self.buffer, chunk)?;
            self.sb.deadline(self.limit);
            self.process.call(&mut self.sb.store, (chunk.len() / self.channels) as i32).map_err(map_err)?;
            let r = self.sb.range(self.buffer as i32, chunk.len() * 4)?;
            let mem = &self.sb.memory.data(&self.sb.store)[r];
            for (s, b) in chunk.iter_mut().zip(mem.chunks_exact(4)) {
                let v = f32::from_le_bytes(b.try_into().unwrap());
                // Kaputte Werte (NaN, riesig) dürfen nie bis zu den Lautsprechern kommen
                *s = if v.is_finite() { v.clamp(-4.0, 4.0) } else { 0.0 };
            }
        }
        Ok(())
    }

    pub fn reset(&mut self) -> Result<(), WasmError> {
        self.sb.deadline(self.limit);
        self.reset.call(&mut self.sb.store, ()).map_err(map_err)
    }
}

// ---------------------------------------------------------------- Generator

pub struct WasmGenerator {
    sb: Sandbox,
    render: TypedFunc<(i32, i32, f32), i32>,
    limit: Duration,
}

impl WasmGenerator {
    pub fn new(m: &WasmModule, param_count: usize, limit: Duration) -> Result<Self, WasmError> {
        let (mut sb, i) = Sandbox::new(m, GENERATOR_MEMORY)?;
        let params = sb.func::<(), i32>(&i, "meldori_params").call(&mut sb.store, ()).map_err(map_err)?;
        sb.range(params, param_count * 4)?;
        sb.params_ptr = Some(params as u32 as usize);
        Ok(Self { render: sb.func(&i, "meldori_render"), sb, limit })
    }

    /// Erzeugt ein RGBA8-Bild.
    pub fn render(&mut self, width: u32, height: u32, time: f32, params: &[f32]) -> Result<Vec<u8>, WasmError> {
        self.sb.set_params(params)?;
        self.sb.deadline(self.limit);
        let ptr = self.render.call(&mut self.sb.store, (width as i32, height as i32, time)).map_err(map_err)?;
        let r = self.sb.range(ptr, width as usize * height as usize * 4)?;
        Ok(self.sb.memory.data(&self.sb.store)[r].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Audio-Effekt in WAT: Puffer bei 1024, Parameter bei 0; `body` steht in meldori_process.
    fn audio(body: &str, extra: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module
              {extra}
              (memory (export "memory") 1)
              (func (export "meldori_init") (param i32 i32 i32) (result i32) i32.const 0)
              (func (export "meldori_params") (result i32) i32.const 0)
              (func (export "meldori_buffer") (result i32) i32.const 1024)
              (func (export "meldori_reset"))
              (func (export "meldori_process") (param $n i32) (local $i i32) {body}))"#
        ))
        .unwrap()
    }

    /// Multipliziert jeden Wert mit params[0].
    const GAIN: &str = r#"
        (local.set $n (i32.mul (local.get $n) (i32.const 2)))
        (block $done (loop $l
          (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
          (f32.store (i32.add (i32.const 1024) (i32.shl (local.get $i) (i32.const 2)))
            (f32.mul (f32.load (i32.add (i32.const 1024) (i32.shl (local.get $i) (i32.const 2)))) (f32.load (i32.const 0))))
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br $l)))"#;

    #[test]
    fn audio_effect_processes_samples() {
        let m = WasmModule::compile(&audio(GAIN, ""), Kind::AudioEffect).unwrap();
        let mut fx = AudioEffect::new(&m, 48_000, 2, 256, 1, Duration::from_millis(100)).unwrap();
        // 600 Frames > max_frames → wird in Stücken bearbeitet
        let mut s: Vec<f32> = (0..1200).map(|i| (i % 7) as f32 * 0.1).collect();
        let orig = s.clone();
        fx.process(&mut s, &[0.5]).unwrap();
        assert!(s.iter().zip(&orig).all(|(a, b)| (a - b * 0.5).abs() < 1e-6));
        fx.reset().unwrap();
    }

    #[test]
    fn endless_loop_is_aborted() {
        let m = WasmModule::compile(&audio("(loop $l (br $l))", ""), Kind::AudioEffect).unwrap();
        let mut fx = AudioEffect::new(&m, 48_000, 2, 256, 0, Duration::from_millis(50)).unwrap();
        let t = Instant::now();
        let err = fx.process(&mut vec![0.0; 512], &[]).unwrap_err();
        assert_eq!(err, WasmError::Timeout);
        assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    }

    #[test]
    fn rejects_imports_missing_exports_and_bad_signatures() {
        let with_import = audio("", r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#);
        let e = WasmModule::compile(&with_import, Kind::AudioEffect).unwrap_err();
        assert!(e.to_string().contains("Importe"), "{e}");
        let gen_missing = WasmModule::compile(&audio("", ""), Kind::Generator).unwrap_err();
        assert!(gen_missing.to_string().contains("meldori_render"));
        let bad_sig = wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "meldori_params") (result i32) i32.const 0) (func (export "meldori_render") (param i32 i32) (result i32) i32.const 0))"#).unwrap();
        assert!(WasmModule::compile(&bad_sig, Kind::Generator).unwrap_err().to_string().contains("Signatur"));
        assert!(WasmModule::compile(b"kein wasm", Kind::Generator).is_err());
    }

    #[test]
    fn memory_limit_and_bad_pointers() {
        // Will 200 MB wachsen → scheitert am Limit (64 MB) mit Fehler statt Absturz
        let hog = audio("(drop (memory.grow (i32.const 3200))) (unreachable)", "");
        let m = WasmModule::compile(&hog, Kind::AudioEffect).unwrap();
        let mut fx = AudioEffect::new(&m, 48_000, 2, 64, 0, Duration::from_millis(100)).unwrap();
        assert!(matches!(fx.process(&mut vec![0.0; 128], &[]), Err(WasmError::Trap(_))));
        // Puffer-Zeiger außerhalb des Speichers → schon beim Anlegen abgelehnt
        let bad = wat::parse_str(
            r#"(module (memory (export "memory") 1)
              (func (export "meldori_init") (param i32 i32 i32) (result i32) i32.const 0)
              (func (export "meldori_params") (result i32) i32.const 0)
              (func (export "meldori_buffer") (result i32) i32.const 65000)
              (func (export "meldori_reset")) (func (export "meldori_process") (param i32)))"#,
        )
        .unwrap();
        let m = WasmModule::compile(&bad, Kind::AudioEffect).unwrap();
        assert!(AudioEffect::new(&m, 48_000, 2, 1024, 0, Duration::from_millis(100)).is_err());
    }

    #[test]
    fn generator_renders_pixels() {
        // Füllt w*h*4 Bytes ab Adresse 64 mit 200
        let g = wat::parse_str(
            r#"(module (memory (export "memory") 2)
              (func (export "meldori_params") (result i32) i32.const 0)
              (func (export "meldori_render") (param $w i32) (param $h i32) (param $t f32) (result i32)
                (memory.fill (i32.const 64) (i32.const 200) (i32.mul (i32.mul (local.get $w) (local.get $h)) (i32.const 4)))
                i32.const 64))"#,
        )
        .unwrap();
        let m = WasmModule::compile(&g, Kind::Generator).unwrap();
        let mut gen_ = WasmGenerator::new(&m, 0, Duration::from_millis(200)).unwrap();
        let px = gen_.render(16, 8, 0.0, &[]).unwrap();
        assert_eq!(px.len(), 16 * 8 * 4);
        assert!(px.iter().all(|&b| b == 200));
        // Zu groß für den Speicher → Fehler statt Lesen außerhalb
        assert!(gen_.render(1000, 1000, 0.0, &[]).is_err());
    }
}
