//! Nachgebauter After-Effects-Host (Plug-in-Schnittstelle „PF“ und Suite-Verwaltung „PICA“).
#![allow(clippy::missing_safety_doc, function_casts_as_integer, dead_code)]

use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;

// ------------------------------------------------------------------ Windows

unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const c_char) -> *mut c_void;
}

unsafe extern "system" {
    fn VirtualProtect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
}

/// Meldungsfenster des Plugins nicht zeigen, sondern mitschreiben (sonst wartet es auf einen Klick).
unsafe extern "system" fn fake_message_box(_: *mut c_void, text: *const u16, caption: *const u16, _: u32) -> i32 {
    let s = |p: *const u16| if p.is_null() { String::new() } else { let n = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count(); String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) }) };
    eprintln!("[aex] Meldung „{}“: {}", s(caption), s(text));
    1
}

/// Einträge in der Importtabelle des geladenen Plugins umbiegen.
unsafe fn patch_imports(module: *mut c_void, hooks: &[(&str, usize)]) {
    let base = module as *mut u8;
    let rd = |off: usize| unsafe { (base.add(off) as *const u32).read_unaligned() } as usize;
    let pe = rd(0x3c);
    let imports = rd(pe + 24 + 112 + 8); // Datenverzeichnis 1 (64-Bit-Optionalkopf)
    let mut d = imports;
    while rd(d + 12) != 0 {
        let (ilt, iat) = (rd(d), rd(d + 16));
        let mut k = 0;
        loop {
            let entry = unsafe { (base.add(if ilt != 0 { ilt } else { iat } + 8 * k) as *const u64).read_unaligned() };
            if entry == 0 {
                break;
            }
            if entry >> 63 == 0 {
                let name = unsafe { CStr::from_ptr(base.add(entry as usize + 2) as *const c_char) }.to_string_lossy();
                if let Some((_, f)) = hooks.iter().find(|(n, _)| *n == name) {
                    let slot = unsafe { base.add(iat + 8 * k) } as *mut usize;
                    let mut old = 0;
                    unsafe {
                        VirtualProtect(slot as *mut c_void, 8, 0x04, &mut old);
                        *slot = *f;
                        VirtualProtect(slot as *mut c_void, 8, old, &mut old);
                    }
                }
            }
            k += 1;
        }
        d += 20;
    }
}

unsafe extern "system" {
    fn AddVectoredExceptionHandler(first: u32, h: unsafe extern "system" fn(*mut [*mut u8; 2]) -> i32) -> *mut c_void;
}
static MODULE_BASE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Ausnahmen mitschreiben (Adresse relativ zum Plugin, wichtigste Register), dann weiterreichen.
unsafe extern "system" fn on_exception(p: *mut [*mut u8; 2]) -> i32 {
    let (rec, ctx) = unsafe { ((*p)[0], (*p)[1]) };
    let code = unsafe { (rec as *const u32).read() };
    if code == 0x406D1388 || code == 0x40010006 || code == 0x4001000A { return 0; } // Thread-Namen, Debug-Ausgabe
    let addr = unsafe { (rec.add(16) as *const usize).read() };
    let r = |o: usize| unsafe { (ctx.add(o) as *const usize).read() };
    let base = MODULE_BASE.load(std::sync::atomic::Ordering::Relaxed);
    let info = unsafe { (rec.add(32) as *const [usize; 2]).read() };
    eprintln!("[aex] Ausnahme {code:#x} bei Plugin+{:#x} (abs {addr:#x}) Info {:x?} rax={:#x} rcx={:#x} rdx={:#x} rbx={:#x} rsi={:#x} rdi={:#x} r8={:#x} r9={:#x} rsp={:#x}",
        addr.wrapping_sub(base), info, r(0x78), r(0x80), r(0x88), r(0x90), r(0xA8), r(0xB0), r(0xB8), r(0xC0), r(0x98));
    0
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ------------------------------------------------------------------ Platzhalter

static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Unbekannte Host-Funktion: Aufruf melden, „kein Fehler“ zurückgeben.
pub fn stub_hit(i: usize, a: [usize; 6]) -> i32 {
    let name = NAMES.lock().unwrap().get(i).cloned().unwrap_or_default();
    eprintln!("[aex] unbekannt {name}({:#x}, {:#x}, {:#x}, {:#x})", a[0], a[1], a[2], a[3]);
    0
}

/// Funktionstabelle aus Platzhaltern, Einträge heißen „<name>#<n>“.
fn stub_table(name: &str, n: usize) -> *mut usize {
    let mut names = NAMES.lock().unwrap();
    let mut t = Vec::with_capacity(n);
    for k in 0..n {
        let i = names.len();
        assert!(i < crate::stubs::N, "Platzhalter-Vorrat erschöpft");
        names.push(format!("{name}#{k}"));
        t.push(crate::stubs::STUBS[i] as usize);
    }
    Box::leak(t.into_boxed_slice()).as_mut_ptr()
}

// ------------------------------------------------------------------ PICA (Suiten)

#[repr(C)]
struct SpBasicSuite {
    acquire: unsafe extern "C" fn(*const c_char, i32, *mut *const c_void) -> i32,
    release: unsafe extern "C" fn(*const c_char, i32) -> i32,
    is_equal: unsafe extern "C" fn(*const c_char, *const c_char) -> u8,
    allocate: unsafe extern "C" fn(usize, *mut *mut c_void) -> i32,
    free: unsafe extern "C" fn(*mut c_void) -> i32,
    reallocate: unsafe extern "C" fn(*mut c_void, usize, *mut *mut c_void) -> i32,
    undefined: unsafe extern "C" fn() -> i32,
}

static SUITES: Mutex<Option<HashMap<(String, i32), usize>>> = Mutex::new(None);

unsafe extern "C" fn sp_acquire(name: *const c_char, version: i32, suite: *mut *const c_void) -> i32 {
    let n = unsafe { CStr::from_ptr(name) }.to_string_lossy().to_string();
    let mut map = SUITES.lock().unwrap();
    let map = map.get_or_insert_with(HashMap::new);
    let t = *map.entry((n.clone(), version)).or_insert_with(|| {
        eprintln!("[aex] Suite angefordert: {n} v{version}");
        stub_table(&format!("{n} v{version}"), 64) as usize
    });
    unsafe { *suite = t as *const c_void };
    0
}
unsafe extern "C" fn sp_release(_: *const c_char, _: i32) -> i32 {
    0
}
unsafe extern "C" fn sp_is_equal(a: *const c_char, b: *const c_char) -> u8 {
    unsafe { (CStr::from_ptr(a) == CStr::from_ptr(b)) as u8 }
}
unsafe extern "C" fn sp_alloc(size: usize, out: *mut *mut c_void) -> i32 {
    unsafe { *out = libc_malloc(size) };
    0
}
unsafe extern "C" fn sp_free(p: *mut c_void) -> i32 {
    unsafe { libc_free(p) };
    0
}
unsafe extern "C" fn sp_realloc(p: *mut c_void, size: usize, out: *mut *mut c_void) -> i32 {
    unsafe { *out = libc_realloc(p, size) };
    0
}
unsafe extern "C" fn sp_undefined() -> i32 {
    0
}

unsafe extern "C" {
    #[link_name = "malloc"]
    fn libc_malloc(n: usize) -> *mut c_void;
    #[link_name = "free"]
    fn libc_free(p: *mut c_void);
    #[link_name = "realloc"]
    fn libc_realloc(p: *mut c_void, n: usize) -> *mut c_void;
}

static BASIC: SpBasicSuite = SpBasicSuite {
    acquire: sp_acquire,
    release: sp_release,
    is_equal: sp_is_equal,
    allocate: sp_alloc,
    free: sp_free,
    reallocate: sp_realloc,
    undefined: sp_undefined,
};

// ------------------------------------------------------------------ PF-Strukturen (Offsets x64)

/// Offsets in PF_InData (nach der öffentlichen Doku nachgerechnet).
mod ind {
    pub const INTER: usize = 0; // 22 Zeiger
    pub const UTILS: usize = 176;
    pub const EFFECT_REF: usize = 184;
    pub const QUALITY: usize = 192;
    pub const VERSION: usize = 196; // i16 major, i16 minor
    pub const APPL_ID: usize = 204;
    pub const NUM_PARAMS: usize = 208;
    pub const CURRENT_TIME: usize = 224;
    pub const TIME_STEP: usize = 228;
    pub const TOTAL_TIME: usize = 232;
    pub const LOCAL_TIME_STEP: usize = 236;
    pub const TIME_SCALE: usize = 240;
    pub const EXTENT_HINT: usize = 260;
    pub const WIDTH: usize = 252;
    pub const HEIGHT: usize = 256;
    pub const DOWNSAMPLE_X: usize = 284;
    pub const DOWNSAMPLE_Y: usize = 292;
    pub const PIXEL_ASPECT: usize = 300;
    pub const GLOBAL_DATA: usize = 312;
    pub const SEQUENCE_DATA: usize = 320;
    pub const PICA: usize = 384; // von Saber bestätigt (liest in_data+0x180)
    pub const SIZE: usize = 1024;
}

/// Offsets in PF_OutData.
mod outd {
    pub const NAME: usize = 4;
    pub const GLOBAL_DATA: usize = 40;
    pub const NUM_PARAMS: usize = 48;
    pub const SEQUENCE_DATA: usize = 56;
    pub const OUT_FLAGS: usize = 96;
    pub const RETURN_MSG: usize = 100;
    pub const OUT_FLAGS2: usize = 400; // von Saber bestätigt
    pub const SIZE: usize = 2048;
}

const PF_CMD_GLOBAL_SETUP: i32 = 1;
const PF_CMD_PARAMS_SETUP: i32 = 4;

type PluginMain = unsafe extern "C" fn(i32, *mut u8, *mut u8, *mut *mut u8, *mut u8, *mut c_void) -> i32;

struct Buf(Vec<u64>);
impl Buf {
    fn new(bytes: usize) -> Self {
        Buf(vec![0; bytes / 8])
    }
    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr() as *mut u8
    }
    fn w<T: Copy>(&mut self, off: usize, v: T) {
        unsafe { (self.ptr().add(off) as *mut T).write_unaligned(v) }
    }
    fn r<T: Copy>(&mut self, off: usize) -> T {
        unsafe { (self.ptr().add(off) as *const T).read_unaligned() }
    }
    fn cstr(&mut self, off: usize, max: usize) -> String {
        let s = unsafe { std::slice::from_raw_parts(self.ptr().add(off), max) };
        let end = s.iter().position(|b| *b == 0).unwrap_or(max);
        String::from_utf8_lossy(&s[..end]).to_string()
    }
}

// ------------------------------------------------------------------ Regler sammeln (add_param)

static PARAMS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
const PARAM_DEF_COPY: usize = 512;
/// Mindestgröße von PF_ParamDef (Kopf 56 + PF_LayerDef 120): mehr darf nicht in Plugin-Speicher geschrieben werden.
const PARAM_DEF_SIZE: usize = 176;

unsafe extern "C" fn add_param(_effect: *mut c_void, index: i32, def: *const u8) -> i32 {
    let raw = unsafe { std::slice::from_raw_parts(def, PARAM_DEF_COPY) }.to_vec();
    eprintln!("[aex] add_param({index})");
    PARAMS.lock().unwrap().push(raw);
    0
}

fn param_json(raw: &[u8]) -> Value {
    let ty = i32::from_le_bytes(raw[12..16].try_into().unwrap());
    let end = raw[16..48].iter().position(|b| *b == 0).unwrap_or(32);
    let name = String::from_utf8_lossy(&raw[16..16 + end]).to_string();
    let kind = match ty {
        0 => "layer",
        1 => "slider",
        2 => "fixed-slider",
        3 => "angle",
        4 => "checkbox",
        5 => "color",
        6 => "point",
        7 => "popup",
        8 => "custom",
        9 => "no-data",
        10 => "float-slider",
        11 => "arbitrary",
        12 => "path",
        13 => "group-start",
        14 => "group-end",
        15 => "button",
        18 => "point-3d",
        _ => "?",
    };
    json!({ "name": name, "type": kind, "type_id": ty })
}

/// Regler im Meldori-Format (ParamSpec), `None` für Gruppen, Ebenen und andere nicht abbildbare Typen.
fn spec_json(index: usize, raw: &[u8]) -> Option<Value> {
    let ty = i32::from_le_bytes(raw[12..16].try_into().unwrap());
    let end = raw[16..48].iter().position(|b| *b == 0).unwrap_or(32);
    let name = String::from_utf8_lossy(&raw[16..16 + end]).to_string();
    let u = &raw[PARAM_UNION..];
    let i32at = |o: usize| i32::from_le_bytes(u[o..o + 4].try_into().unwrap());
    let f32at = |o: usize| f32::from_le_bytes(u[o..o + 4].try_into().unwrap()) as f64;
    let fixed = |o: usize| i32at(o) as f64 / 65536.0;
    let kind = match ty {
        10 => {
            let (min, max) = (f32at(56), f32at(60));
            let v = f64::from_le_bytes(u[0..8].try_into().unwrap());
            let (min, max) = if min < max { (min, max) } else { (v.min(0.0), v.max(100.0)) };
            json!({ "type": "float", "min": min, "max": max, "default": v })
        }
        1 => json!({ "type": "int", "min": i32at(76), "max": i32at(80), "default": i32at(0) }),
        2 => json!({ "type": "float", "min": fixed(76), "max": fixed(80), "default": fixed(0) }),
        3 => json!({ "type": "angle", "default": fixed(0) }),
        4 => json!({ "type": "bool", "default": i32at(0) != 0 }),
        5 => json!({ "type": "color", "default": format!("#{:02x}{:02x}{:02x}{:02x}", u[1], u[2], u[3], u[0]) }),
        6 => json!({ "type": "point", "default": [fixed(12) / 100.0, fixed(16) / 100.0] }),
        7 => {
            let ptr = usize::from_le_bytes(u[8..16].try_into().unwrap());
            let names = if ptr == 0 { String::new() } else { unsafe { CStr::from_ptr(ptr as *const c_char) }.to_string_lossy().to_string() };
            let options: Vec<Value> = names.split('|').map(|n| json!({ "label": { "en": n } })).collect();
            json!({ "type": "enum", "options": options, "default": (i32at(0) - 1).max(0) })
        }
        _ => return None,
    };
    let mut spec = json!({ "id": format!("p{index}"), "label": { "en": name } });
    spec.as_object_mut().unwrap().extend(kind.as_object().unwrap().clone());
    Some(spec)
}

// ------------------------------------------------------------------ Hilfsfunktionen (PF_UtilCallbacks)

/// Handle = Zeiger auf [Daten, Größe]; `*handle` ist der Datenzeiger (wie bei AE).
unsafe extern "C" fn h_new(size: u64) -> *mut [usize; 2] {
    let data = unsafe { libc_malloc(size.max(1) as usize) };
    unsafe { std::ptr::write_bytes(data as *mut u8, 0, size as usize) };
    Box::into_raw(Box::new([data as usize, size as usize]))
}
unsafe extern "C" fn h_lock(h: *mut [usize; 2]) -> *mut c_void {
    if h.is_null() { std::ptr::null_mut() } else { unsafe { (*h)[0] as *mut c_void } }
}
unsafe extern "C" fn h_unlock(_: *mut [usize; 2]) {}
unsafe extern "C" fn h_dispose(h: *mut [usize; 2]) {
    if !h.is_null() {
        unsafe { libc_free((*h)[0] as *mut c_void) };
        drop(unsafe { Box::from_raw(h) });
    }
}
unsafe extern "C" fn h_size(h: *mut [usize; 2]) -> u64 {
    if h.is_null() { 0 } else { unsafe { (*h)[1] as u64 } }
}
unsafe extern "C" fn h_resize(size: u64, hp: *mut *mut [usize; 2]) -> i32 {
    let h = unsafe { *hp };
    let p = unsafe { libc_realloc((*h)[0] as *mut c_void, size.max(1) as usize) };
    unsafe { *h = [p as usize, size as usize] };
    0
}

macro_rules! f1 { ($($n:ident = $e:expr;)*) => { $(unsafe extern "C" fn $n(x: f64) -> f64 { ($e)(x) })* } }
f1! { m_atan = f64::atan; m_ceil = f64::ceil; m_cos = f64::cos; m_exp = f64::exp; m_fabs = f64::abs; m_floor = f64::floor; m_log = f64::ln; m_log10 = f64::log10; m_sin = f64::sin; m_sqrt = f64::sqrt; m_tan = f64::tan; m_asin = f64::asin; m_acos = f64::acos; }
unsafe extern "C" fn m_atan2(y: f64, x: f64) -> f64 { y.atan2(x) }
unsafe extern "C" fn m_fmod(x: f64, y: f64) -> f64 { x % y }
unsafe extern "C" fn m_hypot(x: f64, y: f64) -> f64 { x.hypot(y) }
unsafe extern "C" fn m_pow(x: f64, y: f64) -> f64 { x.powf(y) }
unsafe extern "C" fn m_strcpy(d: *mut c_char, s: *const c_char) -> *mut c_char {
    let n = unsafe { CStr::from_ptr(s) }.to_bytes_with_nul().len();
    unsafe { std::ptr::copy_nonoverlapping(s, d, n) };
    d
}

/// PF_UtilCallbacks: Platzhalter, die bekannten Einträge echt.
fn utils_table() -> *mut usize {
    let t = stub_table("utils", 72);
    let set = |i: usize, f: usize| unsafe { *t.add(i) = f };
    set(20, h_new as usize);
    set(21, h_lock as usize);
    set(22, h_unlock as usize);
    set(23, h_dispose as usize);
    // 26…45: PF_ANSICallbacks (atan, atan2, ceil, cos, exp, fabs, floor, fmod, hypot, log, log10, pow, sin, sqrt, tan, sprintf, strcpy, asin, acos)
    let ansi: [usize; 19] = [m_atan as usize, m_atan2 as usize, m_ceil as usize, m_cos as usize, m_exp as usize, m_fabs as usize, m_floor as usize, m_fmod as usize, m_hypot as usize, m_log as usize, m_log10 as usize, m_pow as usize, m_sin as usize, m_sqrt as usize, m_tan as usize, 0, m_strcpy as usize, m_asin as usize, m_acos as usize];
    for (k, f) in ansi.iter().enumerate() {
        if *f != 0 {
            set(26 + k, *f);
        }
    }
    set(55, h_size as usize);
    set(58, h_resize as usize);
    t
}

// ------------------------------------------------------------------ Laden und beschreiben

/// Geladenes Plugin mit Host-Zustand.
pub struct Plugin {
    main: PluginMain,
    inp: Buf,
    out: Buf,
    /// Reglerdefinitionen des Plugins (Rohdaten von PF_ParamDef), ohne die Eingangsebene
    pub defs: Vec<Vec<u8>>,
    sequence_ready: bool,
    /// Werte wurden von außen gesetzt (dann keine Standardwerte umrechnen)
    pub values_set: bool,
}

/// Aktuelle Regler (Index 0 = Eingangsebene) für checkout_param.
static CURRENT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

unsafe extern "C" fn checkout_param(_e: *mut c_void, index: i32, _t: i32, _s: i32, _sc: u32, param: *mut u8) -> i32 {
    let cur = CURRENT.lock().unwrap();
    match cur.get(index as usize) {
        Some(src) => {
            unsafe { std::ptr::copy_nonoverlapping(*src as *const u8, param, PARAM_DEF_SIZE) };
            0
        }
        None => {
            eprintln!("[aex] checkout_param({index}) unbekannt");
            516
        }
    }
}
unsafe extern "C" fn checkin_param(_e: *mut c_void, _p: *mut u8) -> i32 {
    0
}
unsafe extern "C" fn ok0() -> i32 {
    0
}

/// Offsets in PF_ParamDef / PF_LayerDef.
const PARAM_TYPE: usize = 12;
const PARAM_UNION: usize = 56;
mod world {
    pub const WORLD_FLAGS: usize = 16;
    pub const DATA: usize = 24;
    pub const ROWBYTES: usize = 32;
    pub const WIDTH: usize = 36;
    pub const HEIGHT: usize = 40;
    pub const EXTENT: usize = 44;
    pub const PIX_ASPECT: usize = 88;
    pub const SIZE: usize = 128;
}

const PF_CMD_SEQUENCE_SETUP: i32 = 5;
const PF_CMD_SMART_PRE_RENDER: i32 = 23;
const PF_CMD_SMART_RENDER: i32 = 24;
const PF_OUTFLAG2_SUPPORTS_SMART_RENDER: u32 = 1 << 10;

/// Welten für Smart Render (Eingang und Ausgabe), als Rohzeiger auf PF_EffectWorld.
static SMART_IN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SMART_OUT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SMART_SIZE: Mutex<(i32, i32)> = Mutex::new((0, 0));

/// PF_PreRenderCallbacks.checkout_layer: Eingang ist das ganze Bild.
unsafe extern "C" fn pre_checkout_layer(_e: *mut c_void, index: i32, id: i32, _req: *const u8, _t: i32, _s: i32, _sc: u32, result: *mut u8) -> i32 {
    let (w, h) = *SMART_SIZE.lock().unwrap();
    eprintln!("[aex] checkout_layer(index {index}, id {id})");
    let wr = |off: usize, v: i32| unsafe { (result.add(off) as *mut i32).write_unaligned(v) };
    for (k, v) in [0, 0, w, h, 0, 0, w, h].iter().enumerate() {
        wr(4 * k, *v); // result_rect, max_result_rect
    }
    wr(32, 1); // par num
    wr(36, 1); // par den
    wr(48, w); // ref_width
    wr(52, h); // ref_height
    0
}
unsafe extern "C" fn pre_guid_mix(_e: *mut c_void, _n: u32, _b: *const c_void) -> i32 {
    0
}
unsafe extern "C" fn smart_checkout_pixels(_e: *mut c_void, id: i32, pixels: *mut usize) -> i32 {
    eprintln!("[aex] checkout_layer_pixels({id})");
    unsafe { *pixels = SMART_IN.load(std::sync::atomic::Ordering::Relaxed) };
    0
}
unsafe extern "C" fn smart_checkin_pixels(_e: *mut c_void, _id: i32) -> i32 {
    0
}
unsafe extern "C" fn smart_checkout_output(_e: *mut c_void, out: *mut usize) -> i32 {
    eprintln!("[aex] checkout_output");
    unsafe { *out = SMART_OUT.load(std::sync::atomic::Ordering::Relaxed) };
    0
}

const PF_CMD_FRAME_SETUP: i32 = 10;
const PF_CMD_RENDER: i32 = 11;
const PF_CMD_FRAME_SETDOWN: i32 = 12;

/// Kopie der Welt aus der Eingangsebenen-Definition (Smart Render reicht Welten einzeln heraus).
fn defs_world(layer_def: &[u8]) -> Vec<u8> {
    layer_def[PARAM_UNION..PARAM_UNION + world::SIZE].to_vec()
}

/// 8-Bit-Bild im AE-Format (ARGB je Pixel).
fn fill_world(w: &mut [u8], data: *mut u8, width: i32, height: i32) {
    let wr = |off: usize, v: &[u8], w: &mut [u8]| w[off..off + v.len()].copy_from_slice(v);
    wr(world::DATA, &(data as usize).to_le_bytes(), w);
    wr(world::ROWBYTES, &(width * 4).to_le_bytes(), w);
    wr(world::WIDTH, &width.to_le_bytes(), w);
    wr(world::HEIGHT, &height.to_le_bytes(), w);
    for (k, v) in [0, 0, width, height].iter().enumerate() {
        wr(world::EXTENT + 4 * k, &v.to_le_bytes(), w);
    }
    wr(world::PIX_ASPECT, &1i32.to_le_bytes(), w);
    wr(world::PIX_ASPECT + 4, &1u32.to_le_bytes(), w);
    let _ = world::WORLD_FLAGS;
}

impl Plugin {
    pub fn load(path: &str) -> Result<Self, String> {
        let lib = unsafe { LoadLibraryW(wide(path).as_ptr()) };
        if lib.is_null() {
            return Err(format!("Plugin lässt sich nicht laden: {path}"));
        }
        MODULE_BASE.store(lib as usize, std::sync::atomic::Ordering::Relaxed);
        unsafe { AddVectoredExceptionHandler(1, on_exception) };
        unsafe { patch_imports(lib, &[("MessageBoxW", fake_message_box as *const () as usize)]) };
        let main = unsafe { GetProcAddress(lib, c"PluginMain".as_ptr()) };
        let main = if main.is_null() { unsafe { GetProcAddress(lib, c"EffectMain".as_ptr()) } } else { main };
        if main.is_null() {
            return Err("Kein Einsprung (PluginMain/EffectMain)".into());
        }
        let main: PluginMain = unsafe { std::mem::transmute(main) };

        let mut inp = Buf::new(ind::SIZE);
        let out = Buf::new(outd::SIZE);
        let inter = stub_table("inter", 22);
        let set = |k: usize, f: usize| unsafe { *inter.add(k) = f };
        set(0, checkout_param as *const () as usize);
        set(1, checkin_param as *const () as usize);
        set(2, add_param as *const () as usize);
        set(3, ok0 as *const () as usize); // abort
        set(4, ok0 as *const () as usize); // progress
        for k in 0..22 {
            inp.w(ind::INTER + 8 * k, unsafe { *inter.add(k) });
        }
        inp.w(ind::UTILS, utils_table() as usize);
        inp.w(ind::EFFECT_REF, 0x5ef0_0001usize);
        inp.w(ind::QUALITY, 1i32);
        inp.w(ind::VERSION, 13i16);
        inp.w(ind::VERSION + 2, 28i16);
        inp.w(ind::APPL_ID, i32::from_be_bytes(*b"FXTC"));
        inp.w(ind::TIME_SCALE, 30u32);
        for off in [ind::DOWNSAMPLE_X, ind::DOWNSAMPLE_Y, ind::PIXEL_ASPECT] {
            inp.w(off, 1i32);
            inp.w(off + 4, 1u32);
        }
        inp.w(ind::PICA, &BASIC as *const SpBasicSuite as usize);
        let mut p = Plugin { main, inp, out, defs: vec![], sequence_ready: false, values_set: false };
        p.call(PF_CMD_GLOBAL_SETUP, std::ptr::null_mut(), std::ptr::null_mut())?;
        if std::env::var("AEX_DUMP").is_ok() {
            for off in (0..outd::SIZE).step_by(4) {
                let v: u32 = p.out.r(off);
                if v != 0 { eprintln!("[aex] out_data+{off}: {v:#x}"); }
            }
        }
        let gd: usize = p.out.r(outd::GLOBAL_DATA);
        p.inp.w(ind::GLOBAL_DATA, gd);
        PARAMS.lock().unwrap().clear();
        p.call(PF_CMD_PARAMS_SETUP, std::ptr::null_mut(), std::ptr::null_mut())?;
        p.defs = std::mem::take(&mut *PARAMS.lock().unwrap());
        Ok(p)
    }

    fn call(&mut self, cmd: i32, params: *mut *mut u8, output: *mut u8) -> Result<(), String> {
        let err = unsafe { (self.main)(cmd, self.inp.ptr(), self.out.ptr(), params, output, std::ptr::null_mut()) };
        if err != 0 {
            let msg = self.out.cstr(outd::RETURN_MSG, 256);
            return Err(format!("Befehl {cmd} meldet Fehler {err} {msg}"));
        }
        Ok(())
    }

    /// SmartFX: erst SMART_PRE_RENDER (Bereiche aushandeln), dann SMART_RENDER mit Rückrufen.
    fn smart_render(&mut self, ptrs: &mut [*mut u8], in_world: &mut [u8], out_world: &mut [u8], w: i32, h: i32) -> Result<(), String> {
        *SMART_SIZE.lock().unwrap() = (w, h);
        SMART_IN.store(in_world.as_mut_ptr() as usize, std::sync::atomic::Ordering::Relaxed);
        SMART_OUT.store(out_world.as_mut_ptr() as usize, std::sync::atomic::Ordering::Relaxed);
        // PF_RenderRequest (44 Byte): rect, field, channel_mask, preserve…, reserved
        let mut request = [0u8; 44];
        for (k, v) in [0, 0, w, h].iter().enumerate() {
            request[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
        request[20..24].copy_from_slice(&0xFu32.to_le_bytes()); // alle Kanäle
        // PF_PreRenderInput: request, bitdepth (8), gpu …
        let mut pre_in = vec![0u8; 128];
        pre_in[..44].copy_from_slice(&request);
        pre_in[44..46].copy_from_slice(&8i16.to_le_bytes());
        let mut pre_out = vec![0u8; 128];
        let pre_cb: [usize; 2] = [pre_checkout_layer as *const () as usize, pre_guid_mix as *const () as usize];
        let mut extra: [usize; 3] = [pre_in.as_mut_ptr() as usize, pre_out.as_mut_ptr() as usize, pre_cb.as_ptr() as usize];
        let err = unsafe { (self.main)(PF_CMD_SMART_PRE_RENDER, self.inp.ptr(), self.out.ptr(), ptrs.as_mut_ptr(), std::ptr::null_mut(), extra.as_mut_ptr() as *mut c_void) };
        let rect: [i32; 4] = std::array::from_fn(|k| i32::from_le_bytes(pre_out[4 * k..4 * k + 4].try_into().unwrap()));
        eprintln!("[aex] SMART_PRE_RENDER → {err}, Ergebnis {rect:?}");
        if err != 0 {
            return Err(format!("SMART_PRE_RENDER meldet Fehler {err}"));
        }
        let pre_data = usize::from_le_bytes(pre_out[40..48].try_into().unwrap());
        // PF_SmartRenderInput: request, bitdepth, pre_render_data, gpu …
        let mut sm_in = vec![0u8; 128];
        sm_in[..44].copy_from_slice(&request);
        sm_in[44..46].copy_from_slice(&8i16.to_le_bytes());
        sm_in[48..56].copy_from_slice(&pre_data.to_le_bytes());
        let sm_cb: [usize; 3] = [smart_checkout_pixels as *const () as usize, smart_checkin_pixels as *const () as usize, smart_checkout_output as *const () as usize];
        let mut extra: [usize; 2] = [sm_in.as_mut_ptr() as usize, sm_cb.as_ptr() as usize];
        let err = unsafe { (self.main)(PF_CMD_SMART_RENDER, self.inp.ptr(), self.out.ptr(), ptrs.as_mut_ptr(), std::ptr::null_mut(), extra.as_mut_ptr() as *mut c_void) };
        eprintln!("[aex] SMART_RENDER → {err}");
        if err != 0 {
            return Err(format!("SMART_RENDER meldet Fehler {err}"));
        }
        Ok(())
    }

    pub fn describe(&self) -> Value {
        let params: Vec<Value> = self.defs.iter().map(|r| param_json(r)).collect();
        let specs: Vec<Value> = self.defs.iter().enumerate().filter_map(|(i, r)| spec_json(i + 1, r)).collect();
        json!({ "params": params, "specs": specs })
    }

    /// Reglerwerte von Meldori setzen: `values[i]` gehört zum AE-Regler i (1-basiert), Komponenten wie in Meldori.
    pub fn set_values(&mut self, values: &[(usize, Vec<f64>)], width: i32, height: i32) {
        for (index, v) in values {
            let Some(d) = self.defs.get_mut(index - 1) else { continue };
            let ty = i32::from_le_bytes(d[PARAM_TYPE..PARAM_TYPE + 4].try_into().unwrap());
            let u = PARAM_UNION;
            let fixed = |x: f64| ((x * 65536.0).round() as i32).to_le_bytes();
            let x = v.first().copied().unwrap_or(0.0);
            match ty {
                10 => d[u..u + 8].copy_from_slice(&x.to_le_bytes()),
                1 | 4 => d[u..u + 4].copy_from_slice(&(x.round() as i32).to_le_bytes()),
                2 | 3 => d[u..u + 4].copy_from_slice(&fixed(x)),
                7 => d[u..u + 4].copy_from_slice(&(x.round() as i32 + 1).to_le_bytes()),
                5 if v.len() >= 4 => {
                    let b = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                    d[u..u + 4].copy_from_slice(&[b(v[3]), b(v[0]), b(v[1]), b(v[2])]);
                }
                6 if v.len() >= 2 => {
                    d[u..u + 4].copy_from_slice(&fixed(v[0] * width as f64));
                    d[u + 4..u + 8].copy_from_slice(&fixed(v[1] * height as f64));
                }
                _ => {}
            }
        }
        self.values_set = true;
    }

    /// Ein Bild rechnen: `input` ist RGBA (width×height), Ergebnis RGBA.
    pub fn render(&mut self, input: &[u8], width: i32, height: i32, frame: i32) -> Result<Vec<u8>, String> {
        let n = width as usize * height as usize;
        // AE erwartet ARGB
        let mut src: Vec<u8> = input.chunks(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        let mut dst = vec![0u8; n * 4];
        self.inp.w(ind::WIDTH, width);
        self.inp.w(ind::HEIGHT, height);
        self.inp.w(ind::CURRENT_TIME, frame);
        self.inp.w(ind::TIME_STEP, 1i32);
        self.inp.w(ind::LOCAL_TIME_STEP, 1i32);
        self.inp.w(ind::TOTAL_TIME, 300i32);
        for (k, v) in [0, 0, width, height].iter().enumerate() {
            self.inp.w(ind::EXTENT_HINT + 4 * k, *v);
        }
        self.inp.w(ind::NUM_PARAMS, self.defs.len() as i32 + 1);
        if !self.sequence_ready {
            self.call(PF_CMD_SEQUENCE_SETUP, std::ptr::null_mut(), std::ptr::null_mut())?;
            let sd: usize = self.out.r(outd::SEQUENCE_DATA);
            self.inp.w(ind::SEQUENCE_DATA, sd);
            self.sequence_ready = true;
        }
        // Regler: 0 = Eingangsebene, dann die Definitionen des Plugins (Werte = Standardwerte)
        let mut layer = vec![0u8; PARAM_DEF_COPY];
        layer[PARAM_TYPE..PARAM_TYPE + 4].copy_from_slice(&0i32.to_le_bytes());
        fill_world(&mut layer[PARAM_UNION..PARAM_UNION + world::SIZE], src.as_mut_ptr(), width, height);
        let mut defs: Vec<Vec<u8>> = std::iter::once(layer).chain(self.defs.iter().cloned()).collect();
        // Punkte: Standardwert ist in Prozent der Ebene (Fixed 16.16), der Wert in Pixeln
        for d in defs.iter_mut().skip(1) {
            if i32::from_le_bytes(d[PARAM_TYPE..PARAM_TYPE + 4].try_into().unwrap()) == 6 && !self.values_set {
                let u = PARAM_UNION;
                let dx = i32::from_le_bytes(d[u + 12..u + 16].try_into().unwrap()) as i64;
                let dy = i32::from_le_bytes(d[u + 16..u + 20].try_into().unwrap()) as i64;
                d[u..u + 4].copy_from_slice(&((dx * width as i64 / 100) as i32).to_le_bytes());
                d[u + 4..u + 8].copy_from_slice(&((dy * height as i64 / 100) as i32).to_le_bytes());
            }
        }
        let mut ptrs: Vec<*mut u8> = defs.iter_mut().map(|d| d.as_mut_ptr()).collect();
        *CURRENT.lock().unwrap() = ptrs.iter().map(|p| *p as usize).collect();
        let mut out_world = vec![0u8; world::SIZE];
        fill_world(&mut out_world, dst.as_mut_ptr(), width, height);
        let flags2: u32 = self.out.r(outd::OUT_FLAGS2);
        if flags2 & PF_OUTFLAG2_SUPPORTS_SMART_RENDER != 0 {
            self.smart_render(&mut ptrs, &mut defs_world(&defs[0]), &mut out_world, width, height)?;
        } else {
            self.call(PF_CMD_FRAME_SETUP, ptrs.as_mut_ptr(), out_world.as_mut_ptr())?;
            self.call(PF_CMD_RENDER, ptrs.as_mut_ptr(), out_world.as_mut_ptr())?;
            self.call(PF_CMD_FRAME_SETDOWN, ptrs.as_mut_ptr(), out_world.as_mut_ptr())?;
        }
        Ok(dst.chunks(4).flat_map(|p| [p[1], p[2], p[3], p[0]]).collect())
    }
}
