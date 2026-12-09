fn main() {
    println!("cargo:rerun-if-changed=appicon.ico");
    println!("cargo:rerun-if-changed=appicon.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let rc = find_windows_resource_compiler()
        .expect("Der Windows-Ressourcecompiler rc.exe konnte nicht gefunden werden.");
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR fehlt.");
    let resource = std::path::PathBuf::from(out_dir).join("appicon.res");
    let root = std::env::current_dir().expect("Projektverzeichnis konnte nicht ermittelt werden.");

    let status = std::process::Command::new(rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg(root.join("appicon.rc"))
        .current_dir(&root)
        .status()
        .expect("rc.exe konnte nicht gestartet werden.");

    assert!(
        status.success(),
        "rc.exe konnte appicon.rc nicht kompilieren."
    );
    println!(
        "cargo:rustc-link-arg-bins={}",
        resource
            .to_str()
            .expect("Der Pfad zur kompilierten Ressource ist kein UTF-8-Pfad.")
    );
}

fn find_windows_resource_compiler() -> Option<std::path::PathBuf> {
    let windows_kits = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(sdk_versions) = std::fs::read_dir(windows_kits) {
        let mut candidates = sdk_versions
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.join("x64\\rc.exe").is_file())
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| right.cmp(left));
        if let Some(bin_dir) = candidates.first() {
            return Some(bin_dir.join("x64\\rc.exe"));
        }
    }

    None
}
