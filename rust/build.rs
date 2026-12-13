fn main() -> std::io::Result<()> {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        // Núcleo do navegador (WebAssembly): só a parte pura, sem libxml2 nem recursos.
        return Ok(());
    }
    println!("cargo:rerun-if-env-changed=BAIACU_LIBXML2_ESTATICA");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        // Server no Linux (Dockerfile.servidor): a libxml2 estática na versão do Windows.
        if let Some(pasta) = std::env::var_os("BAIACU_LIBXML2_ESTATICA") {
            let lib = std::path::Path::new(&pasta).join("lib");
            println!("cargo:rustc-link-search=native={}", lib.display());
            println!("cargo:rustc-link-lib=static=xml2");
            println!("cargo:rustc-link-lib=m");
        } else {
            println!("cargo:rustc-link-lib=xml2");
        }
        return Ok(());
    }
    // Bibliotecas do Windows de que o libcrypto estático depende.
    for lib in ["crypt32", "ws2_32", "user32", "advapi32", "bcrypt"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    // libxml2 2.11.9 estática (validação contra o XSD).
    println!("cargo:rerun-if-env-changed=BAIACU_NATIVE_LIBS");
    let aqui = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let libs = std::env::var_os("BAIACU_NATIVE_LIBS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(&aqui).join("../../compilacao/terceiros"));
    let libxml2 = libs.join("libxml2");
    println!(
        "cargo:rerun-if-changed={}",
        libxml2.join("libxml2s.lib").display()
    );
    println!("cargo:rustc-link-search=native={}", libxml2.display());
    println!("cargo:rustc-link-lib=static=libxml2s");
    if std::env::var_os("CARGO_FEATURE_SERVIDOR").is_some()
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        incorporar_icone_servidor()?;
    }
    Ok(())
}

fn incorporar_icone_servidor() -> std::io::Result<()> {
    use std::{env, io, path::PathBuf};

    println!("cargo:rerun-if-changed=recursos/baiacu-servidor.rc");
    println!("cargo:rerun-if-changed=recursos/baiacu-servidor.ico");
    let alvo = env::var("TARGET").map_err(io::Error::other)?;
    let destino =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR ausente."))?)
            .join("baiacu-servidor.res");
    let mut rc = find_msvc_tools::find(&alvo, "rc.exe").ok_or_else(|| {
        io::Error::other("Compilador de recursos rc.exe não encontrado no Windows SDK.")
    })?;
    let status = rc
        .current_dir("recursos")
        .args(["/nologo", "/fo"])
        .arg(&destino)
        .arg("baiacu-servidor.rc")
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "Falha ao incorporar o ícone do Baiacu NFS-e Server.",
        ));
    }
    println!(
        "cargo:rustc-link-arg-bin=baiacu-servidor={}",
        destino.display()
    );
    Ok(())
}
