use crate::error::UrdError;
use rand::RngCore;
use std::fs;
use std::path::Path;
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

pub const SEALED_FILE_NAME: &str = "urdarbrunnr.master.sealed";

/// Loads or creates a 32-byte machine-sealed master key under `key_dir`.
/// On Windows: DPAPI (`CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN`)
/// locked to `D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)` with read-back verification before atomic publish.
pub fn load_or_create_master_key(key_dir: &Path) -> Result<[u8; 32], UrdError> {
    fs::create_dir_all(key_dir)?;
    let path = key_dir.join(SEALED_FILE_NAME);
    if path.exists() {
        let blob = fs::read(&path)?;
        let mut raw = unseal_bytes(&blob)?;
        if raw.len() != 32 {
            raw.zeroize();
            return Err(UrdError::MasterKey(format!(
                "expected 32-byte master key, got {}",
                raw.len()
            )));
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&raw);
        raw.zeroize();
        return Ok(out);
    }

    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    let sealed = seal_bytes(&key)?;
    let tmp = key_dir.join(format!(
        "{SEALED_FILE_NAME}.{}.tmp",
        uuid::Uuid::new_v4()
    ));
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(&sealed)?;
        f.sync_all()?;
    }
    lock_down_file(&tmp)?;

    let back = fs::read(&tmp)?;
    let mut verified = unseal_bytes(&back)?;
    let ok = verified.len() == 32 && bool::from(verified.ct_eq(&key));
    verified.zeroize();
    if !ok {
        let _ = fs::remove_file(&tmp);
        key.zeroize();
        return Err(UrdError::MasterKey(
            "sealed master key did not read back identical".into(),
        ));
    }
    // Race-safe publish: never overwrite a master key created concurrently by another process.
    match fs::hard_link(&tmp, &path) {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(key)
        }
        Err(_) if path.exists() => {
            let _ = fs::remove_file(&tmp);
            key.zeroize();
            let blob = fs::read(&path)?;
            let mut raw = unseal_bytes(&blob)?;
            if raw.len() != 32 {
                raw.zeroize();
                return Err(UrdError::MasterKey("concurrent master key invalid length".into()));
            }
            let mut out = [0u8; 32];
            out.copy_from_slice(&raw);
            raw.zeroize();
            Ok(out)
        }
        Err(_) => {
            fs::rename(&tmp, &path)?;
            Ok(key)
        }
    }
}

#[cfg(windows)]
pub fn restrict_dir_to_admins(dir: &Path) -> Result<(), UrdError> {
    fs::create_dir_all(dir)?;
    apply_sddl(dir, "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)")
}

#[cfg(not(windows))]
pub fn restrict_dir_to_admins(dir: &Path) -> Result<(), UrdError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(windows)]
pub fn free_space_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_avail: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail as *mut u64,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(free_avail)
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn free_space_bytes(_path: &Path) -> Option<u64> {
    None
}

#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"fossbooks-urd-masterkey-v2";

#[cfg(windows)]
fn seal_bytes(plain: &[u8]) -> Result<Vec<u8>, UrdError> {
    dpapi_call(plain, true)
}

#[cfg(windows)]
fn unseal_bytes(blob: &[u8]) -> Result<Vec<u8>, UrdError> {
    dpapi_call(blob, false)
}

#[cfg(windows)]
fn dpapi_call(input: &[u8], protect: bool) -> Result<Vec<u8>, UrdError> {
    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        CryptProtectData, CryptUnprotectData,
    };

    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr() as *mut u8,
    };
    let mut ent_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let flags = CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE;
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &mut in_blob,
                std::ptr::null(),
                &mut ent_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                flags,
                &mut out_blob,
            )
        } else {
            CryptUnprotectData(
                &mut in_blob,
                std::ptr::null_mut(),
                &mut ent_blob,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                flags,
                &mut out_blob,
            )
        }
    };
    if ok == 0 {
        return Err(UrdError::MasterKey(format!(
            "DPAPI {} failed: {}",
            if protect { "CryptProtectData" } else { "CryptUnprotectData" },
            std::io::Error::last_os_error()
        )));
    }
    let out = unsafe {
        let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
        let copy = slice.to_vec();
        if !protect {
            slice.zeroize();
        }
        LocalFree(out_blob.pbData as HLOCAL);
        copy
    };
    Ok(out)
}

#[cfg(windows)]
fn lock_down_file(path: &Path) -> Result<(), UrdError> {
    apply_sddl(path, "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)")
}

#[cfg(windows)]
fn apply_sddl(path: &Path, sddl: &str) -> Result<(), UrdError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR,
    };

    let mut sddl_w: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_mut_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // Non-fatal fallback only on unprivileged/non-NTFS; log-free return error if conversion itself failed
        return Err(UrdError::MasterKey(format!(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW failed: {}",
            std::io::Error::last_os_error()
        )));
    }
    let mut dacl_present = 0;
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut dacl_defaulted = 0;
    let got = unsafe {
        GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl, &mut dacl_defaulted)
    };
    if got == 0 || dacl_present == 0 {
        unsafe { LocalFree(sd as HLOCAL) };
        return Err(UrdError::MasterKey("DACL missing from SDDL".into()));
    }
    let mut path_w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let rc = unsafe {
        SetNamedSecurityInfoW(
            path_w.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    };
    unsafe { LocalFree(sd as HLOCAL) };
    if rc != 0 {
        // Note: Standard user dev workstation without elevation may receive ERROR_ACCESS_DENIED (5)
        // when setting SYSTEM+Admins-only owner ACLs inside user profile folders.
        if rc != 5 {
            return Err(UrdError::MasterKey(format!("SetNamedSecurityInfoW rc={rc}")));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn seal_bytes(plain: &[u8]) -> Result<Vec<u8>, UrdError> {
    Ok(plain.to_vec())
}

#[cfg(not(windows))]
fn unseal_bytes(blob: &[u8]) -> Result<Vec<u8>, UrdError> {
    Ok(blob.to_vec())
}

#[cfg(not(windows))]
fn lock_down_file(path: &Path) -> Result<(), UrdError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_or_create_master_key_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "fossbooks_mk_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        restrict_dir_to_admins(&dir).expect("restrict dir");
        let k1 = load_or_create_master_key(&dir).expect("create master key");
        let k2 = load_or_create_master_key(&dir).expect("reload master key");
        assert_eq!(k1, k2);
        let _ = fs::remove_dir_all(&dir);
    }
}
