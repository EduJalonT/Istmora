//! Incrusta el icono y los datos de versión, sin compilador de recursos aparte.
//! Con el toolchain GNU, usa el `ld` de `herramientas` (véase `herramientas/ld.rs`).
use std::path::PathBuf;

const ICON: &str = "recursos/icono.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=ISTMORA_LD_DIR");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.res");
    std::fs::write(&out, resources(&std::fs::read(ICON).expect(ICON))).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        let dir = std::env::var("ISTMORA_LD_DIR").expect("compila con .\\compilar.ps1");
        println!("cargo:rustc-link-arg=-B{dir}");
    }
}

/// Un archivo .res: cada recurso con su cabecera, alineado a 4 bytes.
fn resources(ico: &[u8]) -> Vec<u8> {
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let long = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    let mut res = vec![];
    entry(&mut res, 0, 0, &[]);
    let count = word(4);
    let mut group = ico[..6].to_vec();
    for i in 0..count as usize {
        let e = 6 + 16 * i;
        let (size, at) = (long(e + 8), long(e + 12));
        let id = i as u16 + 1;
        entry(&mut res, 3, id, &ico[at..at + size]);
        group.extend(&ico[e..e + 12]);
        group.extend(id.to_le_bytes());
    }
    entry(&mut res, 14, 1, &group);
    entry(&mut res, 16, 1, &version());
    res
}

fn entry(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, id] {
        res.extend(v.to_le_bytes());
    }
    let (flags, lang) = if kind == 0 { (0u16, 0u16) } else { (0x1030, 0x0C0A) };
    res.extend(0u32.to_le_bytes());
    res.extend(flags.to_le_bytes());
    res.extend(lang.to_le_bytes());
    res.extend([0u8; 8]);
    res.extend(data);
    pad(res);
}

fn pad(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}

/// Nodo de VERSIONINFO: longitud, longitud del valor, tipo, nombre, valor e hijos.
fn node(name: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let len = if text { value.len() / 2 } else { value.len() };
    let mut v = vec![0, 0];
    v.extend((len as u16).to_le_bytes());
    v.extend((text as u16).to_le_bytes());
    v.extend(wide(name));
    pad(&mut v);
    v.extend(value);
    for c in children {
        pad(&mut v);
        v.extend(c);
    }
    let n = (v.len() as u16).to_le_bytes();
    v[..2].copy_from_slice(&n);
    v
}

fn version() -> Vec<u8> {
    let ver = env!("CARGO_PKG_VERSION");
    let p: Vec<u32> = ver.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    let (hi, lo) = (p[0] << 16 | p[1], p[2] << 16);
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0].iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
    let words = [
        ("CompanyName", "Eduardo Jalón"),
        ("FileDescription", "Istmora"),
        ("FileVersion", ver),
        ("InternalName", "istmora"),
        ("LegalCopyright", "© 2026 Eduardo Jalón. Avisos de terceros en LICENCIAS.txt"),
        ("OriginalFilename", "istmora.exe"),
        ("ProductName", "Istmora"),
        ("ProductVersion", ver),
    ];
    let table = node("0C0A04B0", &[], true, &words.map(|(k, v)| node(k, &wide(v), true, &[])));
    let strings = node("StringFileInfo", &[], true, &[table]);
    let langs = node("VarFileInfo", &[], true, &[node("Translation", &[0x0A, 0x0C, 0xB0, 0x04], false, &[])]);
    node("VS_VERSION_INFO", &fixed, false, &[strings, langs])
}
