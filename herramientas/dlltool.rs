//! Sustituto mínimo de `dlltool` para el toolchain GNU de rustup, que no trae
//! el ensamblador (`as.exe`) que el original necesita. Crea la biblioteca de
//! importación con el `rust-lld` del propio toolchain. Lo usa `compilar.ps1`.
use std::process::{exit, Command};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let (Some(def), Some(lib), Some(dll)) = (after("-d"), after("-l"), after("-D")) else {
        eprintln!("uso: dlltool -d entrada.def -D nombre.dll -l salida.lib");
        exit(2);
    };
    // rustc pasa el nombre de la DLL aparte; lld lo lee del propio archivo.
    let text = std::fs::read_to_string(&def).expect("no se puede leer la definición");
    let def = format!("{def}.lld.def");
    std::fs::write(&def, format!("LIBRARY \"{dll}\"\n{text}")).expect("no se puede escribir la definición");
    let lld = std::env::var("RUST_LLD").expect("falta RUST_LLD");
    let s = Command::new(lld)
        .args(["-flavor", "link", "/lib", "/machine:x64"])
        .arg(format!("/def:{def}"))
        .arg(format!("/out:{lib}"))
        .status();
    exit(s.ok().and_then(|s| s.code()).unwrap_or(1));
}