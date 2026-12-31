use flate2::write::GzEncoder;
use flate2::Compression;
use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=FOSSBOOKS_PAYLOAD_PATH");
    println!("cargo:rerun-if-changed=../../assets/branding/fossbooks-setup.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let payload_out = out_dir.join("payload.fbpkg");

    let copied = env::var("FOSSBOOKS_PAYLOAD_PATH")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .map(|src| {
            println!("cargo:rerun-if-changed={}", src.display());
            fs::copy(&src, &payload_out).expect("copy payload.fbpkg");
        })
        .is_some();

    if !copied {
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&[]).unwrap();
        let empty = gz.finish().unwrap();
        fs::write(&payload_out, empty).expect("write empty placeholder payload");
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest_dir
        .join("../../assets/branding/fossbooks-setup.ico")
        .canonicalize()
        .expect("fossbooks-setup.ico missing");
    let ico_rc = ico
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .to_string();

    let rc_path = out_dir.join("fossbooks_setup.rc");
    let obj_path = out_dir.join("fossbooks_setup_res.o");

    let rc = format!(
        r#"1 ICON "{ico_rc}"
1 VERSIONINFO
FILEVERSION 27,1,11,0
PRODUCTVERSION 27,1,11,0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Falcon Technix\0"
      VALUE "FileDescription", "FOSSBooks 27 Windows Setup Installer\0"
      VALUE "FileVersion", "27.001.011\0"
      VALUE "InternalName", "fossbooks-setup.exe\0"
      VALUE "LegalTrademarks", "FOSSBooks, Urdarbrunnr, and Gantry are trademarks of Falcon Technix.\0"
      VALUE "OriginalFilename", "FOSSBooks-Setup-27.001.011-x64.exe\0"
      VALUE "ProductName", "FOSSBooks 27 Setup\0"
      VALUE "ProductVersion", "27.001.011\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    fs::write(&rc_path, rc).expect("write setup rc");

    let status = Command::new("windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj_path)
        .status()
        .expect("run windres");
    assert!(status.success(), "windres failed for fossbooks-setup");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}
