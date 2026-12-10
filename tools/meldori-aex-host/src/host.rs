//! Nachgebauter After-Effects-Host (Plug-in-Schnittstelle „PF“ und Suite-Verwaltung „PICA“).
#![allow(clippy::missing_safety_doc)]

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
    pub const TIME_SCALE: usize = 240;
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
    pub const OUT_FLAGS2: usize = 408;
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
const PARAM_DEF_COPY: usize = 256;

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

pub fn describe(path: &str) -> Result<Value, String> {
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
    let mut out = Buf::new(outd::SIZE);
    // Interaktions-Rückrufe: add_param echt, der Rest meldet sich
    let inter = stub_table("inter", 22);
    unsafe { *inter.add(2) = add_param as *const () as usize };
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
    inp.w(ind::WIDTH, 1920i32);
    inp.w(ind::HEIGHT, 1080i32);
    for off in [ind::DOWNSAMPLE_X, ind::DOWNSAMPLE_Y, ind::PIXEL_ASPECT] {
        inp.w(off, 1i32);
        inp.w(off + 4, 1u32);
    }
    inp.w(ind::PICA, &BASIC as *const SpBasicSuite as usize);

    let err = unsafe { main(PF_CMD_GLOBAL_SETUP, inp.ptr(), out.ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    let name = out.cstr(outd::NAME, 32);
    let msg = out.cstr(outd::RETURN_MSG, 256);
    let flags: u32 = out.r(outd::OUT_FLAGS);
    let flags2: u32 = out.r(outd::OUT_FLAGS2);
    eprintln!("[aex] GLOBAL_SETUP → {err}, Name „{name}“, Flags {flags:#x}/{flags2:#x}, Meldung „{msg}“");
    if err != 0 {
        return Err(format!("GLOBAL_SETUP meldet Fehler {err}: {msg}"));
    }
    let gd: usize = out.r(outd::GLOBAL_DATA);
    inp.w(ind::GLOBAL_DATA, gd);

    let err = unsafe { main(PF_CMD_PARAMS_SETUP, inp.ptr(), out.ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    let num: i32 = out.r(outd::NUM_PARAMS);
    eprintln!("[aex] PARAMS_SETUP → {err}, {num} Regler");
    let params: Vec<Value> = PARAMS.lock().unwrap().iter().map(|r| param_json(r)).collect();
    let _ = (outd::SEQUENCE_DATA, ind::SEQUENCE_DATA, ind::NUM_PARAMS);
    Ok(json!({ "name": name, "out_flags": flags, "out_flags2": flags2, "params_setup_error": err, "num_params": num, "params": params }))
}
