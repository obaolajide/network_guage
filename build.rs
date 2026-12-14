use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    if env::var_os("CARGO_FEATURE_DESKTOP").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
    {
        return;
    }
    for file in [
        "assets/desktop.rc",
        "assets/datatrace.ico",
        "assets/desktop.manifest",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let kit = PathBuf::from(
        env::var_os("ProgramFiles(x86)").expect("Windows Program Files path missing"),
    )
    .join("Windows Kits/10/bin");
    let mut versions = fs::read_dir(kit)
        .expect("Windows SDK missing")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    versions.sort();
    let rc = versions
        .iter()
        .rev()
        .map(|version| version.join("x64/rc.exe"))
        .find(|path| path.is_file())
        .expect("Windows SDK resource compiler rc.exe missing");
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let resource = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("datatrace.res");
    let result = Command::new(rc)
        .arg("/nologo")
        .arg("/I")
        .arg(root.join("assets"))
        .arg("/fo")
        .arg(&resource)
        .arg(root.join("assets/desktop.rc"))
        .status()
        .expect("Could not run Windows resource compiler");
    assert!(
        result.success(),
        "Windows desktop resource compilation failed"
    );
    println!(
        "cargo:rustc-link-arg-bin=datatrace-desktop={}",
        resource.display()
    );
}
