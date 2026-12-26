use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/olympus.ico");
    println!("cargo:rerun-if-changed=assets/olympus.rc");
    println!("cargo:rerun-if-env-changed=RC");

    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let tool = if msvc { "rc.exe" } else { "windres" };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(if msvc {
        "olympus.res"
    } else {
        "olympus.o"
    });
    let mut rc = Command::new(env::var_os("RC").unwrap_or_else(|| tool.into()));
    if msvc {
        rc.args(["/nologo", "/fo"])
            .arg(&out)
            .arg("assets/olympus.rc");
    } else {
        let cc = format!("CC_{}", env::var("TARGET").unwrap().replace('-', "_"));
        println!("cargo:rerun-if-env-changed={cc}");
        if let Some(compiler) = env::var_os(cc) {
            rc.arg("--preprocessor")
                .arg(compiler)
                .args(["--preprocessor-arg=-E", "--preprocessor-arg=-xc"]);
        }
        rc.args(["-J", "rc", "-i", "assets/olympus.rc", "-O", "coff", "-o"])
            .arg(&out);
    }
    assert!(
        rc.status()
            .expect("请将 RC 指向 Windows 资源编译器")
            .success(),
        "图标编译失败"
    );
    println!("cargo:rustc-link-arg-bin=olympus={}", out.display());
}
