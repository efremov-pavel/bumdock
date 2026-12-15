use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    let bases = [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ];
    let mut cands: Vec<PathBuf> = Vec::new();
    for base in bases {
        let Ok(versions) = std::fs::read_dir(base) else { continue };
        for v in versions.flatten() {
            let p = v.path().join("x64").join("rc.exe");
            if p.exists() {
                cands.push(p);
            }
        }
    }
    // берём самую свежую версию SDK
    cands.sort();
    cands.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/bumdock.ico");
    println!("cargo:rerun-if-changed=bumdock.rc");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res = out.join("bumdock.res");
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe не найден: иконка не встроена в exe");
        return;
    };
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(Path::new("bumdock.rc"))
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg={}", res.display()),
        _ => println!("cargo:warning=rc.exe не скомпилировал ресурсы: иконка не встроена"),
    }
}
