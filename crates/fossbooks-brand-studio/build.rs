use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/branding/fossbooks.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest_dir
        .join("../../assets/branding/fossbooks.ico")
        .canonicalize()
        .expect("fossbooks.ico missing");
    let ico_rc = ico
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .to_string();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("fossbooks_brand_studio.rc");
    let obj_path = out_dir.join("fossbooks_brand_studio_res.o");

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
      VALUE "FileDescription", "Merkir Brand Studio White-Label SDK for FOSSBooks\0"
      VALUE "FileVersion", "27.001.011\0"
      VALUE "InternalName", "fossbooks-brand-studio.exe\0"
      VALUE "LegalTrademarks", "Merkir and FOSSBooks are trademarks of Falcon Technix.\0"
      VALUE "OriginalFilename", "fossbooks-brand-studio.exe\0"
      VALUE "ProductName", "Merkir Brand Studio for FOSSBooks 27\0"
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
    fs::write(&rc_path, rc).expect("write brand studio rc");

    let status = Command::new("windres")
        .arg(&rc_path)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj_path)
        .status()
        .expect("run windres");
    assert!(status.success(), "windres failed for fossbooks-brand-studio");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}
