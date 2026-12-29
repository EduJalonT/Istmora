//! `ld` que reenvía al `rust-lld` del toolchain. El `ld` clásico ordena mal las
//! importaciones `raw-dylib` de varias bibliotecas y el programa no arranca, y el
//! `gcc` recortado que trae rustup ignora `-fuse-ld=lld`. Lo usa `compilar.ps1`.
use std::process::{exit, Command};

fn main() {
    let lld = std::env::var("RUST_LLD").expect("falta RUST_LLD");
    let args = std::env::args_os().skip(1).filter(|a| !a.to_string_lossy().starts_with("--sysroot"));
    let s = Command::new(lld).args(["-flavor", "gnu"]).args(args).status();
    exit(s.ok().and_then(|s| s.code()).unwrap_or(1));
}