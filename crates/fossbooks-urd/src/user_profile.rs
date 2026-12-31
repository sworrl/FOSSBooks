use fossbooks_core::{RecentCompanyEntry, UserSessionIdentity};
use std::fs;
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

const RECENT_FILE_NAME: &str = "recent_companies.json";
const USER_DPAPI_ENTROPY: &[u8] = b"FOSSBooks-RDS-UserLogin-v1";

fn sanitize_segment(s: &str) -> String {
    let clean: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "user".into()
    } else {
        clean
    }
}

/// Computes an isolated per-user profile folder so RDS sessions never share saved logins or recent lists.
pub fn user_profile_dir_for(domain: &str, user: &str) -> PathBuf {
    let local_app = std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("FOSSBooks"));
    let dom = if domain.trim().is_empty() {
        "LOCAL".to_string()
    } else {
        sanitize_segment(domain)
    };
    let usr = sanitize_segment(user);
    local_app
        .join("FOSSBooks")
        .join("Users")
        .join(format!("{dom}_{usr}"))
}

pub fn current_user_identity() -> UserSessionIdentity {
    let windows_user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "Admin".into());
    let domain = std::env::var("USERDOMAIN")
        .unwrap_or_else(|_| "LOCAL".into());
    let profile_dir = user_profile_dir_for(&domain, &windows_user);
    UserSessionIdentity {
        windows_user,
        domain,
        profile_dir: profile_dir.to_string_lossy().into_owned(),
        is_isolated_rds_profile: true,
    }
}

/// DPAPI CurrentUser protection (no CRYPTPROTECT_LOCAL_MACHINE), hex-encoded for safe JSON storage.
#[cfg(windows)]
pub fn seal_user_password(plain: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptProtectData,
    };

    if plain.is_empty() {
        return Ok(String::new());
    }
    let bytes = plain.as_bytes();
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut ent_blob = CRYPT_INTEGER_BLOB {
        cbData: USER_DPAPI_ENTROPY.len() as u32,
        pbData: USER_DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &mut in_blob,
            std::ptr::null(),
            &mut ent_blob,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err(format!(
            "CurrentUser CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let encoded = format!("dpapi_cu:{}", hex::encode(slice));
    unsafe {
        LocalFree(out_blob.pbData as HLOCAL);
    }
    Ok(encoded)
}

#[cfg(windows)]
pub fn unseal_user_password(sealed: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptUnprotectData,
    };

    let trimmed = sealed.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let hex_part = trimmed.strip_prefix("dpapi_cu:").unwrap_or(trimmed);
    let raw = hex::decode(hex_part).map_err(|e| format!("decode sealed password: {e}"))?;
    let mut in_blob = CRYPT_INTEGER_BLOB {
        cbData: raw.len() as u32,
        pbData: raw.as_ptr() as *mut u8,
    };
    let mut ent_blob = CRYPT_INTEGER_BLOB {
        cbData: USER_DPAPI_ENTROPY.len() as u32,
        pbData: USER_DPAPI_ENTROPY.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut in_blob,
            std::ptr::null_mut(),
            &mut ent_blob,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 {
        return Err(format!(
            "CurrentUser CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut copy = unsafe {
        let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
        let v = slice.to_vec();
        slice.zeroize();
        LocalFree(out_blob.pbData as HLOCAL);
        v
    };
    let res = String::from_utf8(copy.clone())
        .map_err(|e| format!("unsealed password UTF-8: {e}"));
    copy.zeroize();
    res
}

/// Cryptographically verifies Windows Active Directory / local domain credentials via Win32 `LogonUserW`
/// (`LOGON32_LOGON_NETWORK`). Rejects empty passwords and immediately closes the returned token handle.
#[cfg(windows)]
pub fn verify_windows_domain_logon(username: &str, password: &str) -> Result<String, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

    #[link(name = "advapi32")]
    extern "system" {
        fn LogonUserW(
            lpszusername: *const u16,
            lpszdomain: *const u16,
            lpszpassword: *const u16,
            dwlogontype: u32,
            dwlogonprovider: u32,
            phtoken: *mut HANDLE,
        ) -> i32;
    }

    const LOGON32_LOGON_NETWORK: u32 = 3;
    const LOGON32_PROVIDER_DEFAULT: u32 = 0;

    let raw_user = username.trim();
    if raw_user.is_empty() || password.is_empty() {
        return Err("Windows domain sign-in requires both username and non-empty password.".into());
    }

    let (domain_opt, sam) = if let Some((dom, usr)) = raw_user.split_once('\\') {
        (Some(dom.trim().to_string()), usr.trim().to_string())
    } else if raw_user.contains('@') {
        (None, raw_user.to_string())
    } else {
        let env_dom = std::env::var("USERDNSDOMAIN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| std::env::var("USERDOMAIN").ok().filter(|s| !s.trim().is_empty()));
        (env_dom, raw_user.to_string())
    };
    if sam.is_empty() {
        return Err("Invalid Windows username.".into());
    }

    let mut user_w: Vec<u16> = sam.encode_utf16().chain(std::iter::once(0)).collect();
    let mut pass_w: Vec<u16> = password.encode_utf16().chain(std::iter::once(0)).collect();
    let dom_w: Option<Vec<u16>> = domain_opt
        .as_deref()
        .map(|d| d.encode_utf16().chain(std::iter::once(0)).collect());

    let mut token: HANDLE = std::ptr::null_mut();
    let ok = unsafe {
        LogonUserW(
            user_w.as_ptr(),
            dom_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
            pass_w.as_ptr(),
            LOGON32_LOGON_NETWORK,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    };
    pass_w.zeroize();
    user_w.zeroize();

    if ok != 0 {
        if !token.is_null() {
            unsafe { CloseHandle(token) };
        }
        let canonical = match domain_opt {
            Some(d) if !d.is_empty() => format!("{d}\\{sam}"),
            _ => sam,
        };
        Ok(canonical)
    } else {
        Err(format!(
            "Windows domain authentication failed ({})",
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(not(windows))]
pub fn verify_windows_domain_logon(_username: &str, _password: &str) -> Result<String, String> {
    Err("Windows domain logon is only supported on Windows.".into())
}

#[cfg(not(windows))]
pub fn seal_user_password(plain: &str) -> Result<String, String> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    Ok(format!("local_hex:{}", hex::encode(plain.as_bytes())))
}

#[cfg(not(windows))]
pub fn unseal_user_password(sealed: &str) -> Result<String, String> {
    let hex_part = sealed.trim().strip_prefix("local_hex:").unwrap_or(sealed.trim());
    if hex_part.is_empty() {
        return Ok(String::new());
    }
    let raw = hex::decode(hex_part).map_err(|e| format!("decode password: {e}"))?;
    String::from_utf8(raw).map_err(|e| format!("utf8 password: {e}"))
}

pub fn load_recent_companies_from(profile_dir: &Path) -> Vec<RecentCompanyEntry> {
    let path = profile_dir.join(RECENT_FILE_NAME);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<RecentCompanyEntry>>(&raw).unwrap_or_default()
}

fn atomic_write_string(path: &Path, content: &str) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
        uuid::Uuid::new_v4()
    ));
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        let res = fs::rename(&tmp, path).map_err(|e2| format!("{e}; {e2}"));
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return res;
    }
    Ok(())
}

pub fn save_recent_company_in(
    profile_dir: &Path,
    entry: RecentCompanyEntry,
) -> Result<Vec<RecentCompanyEntry>, String> {
    fs::create_dir_all(profile_dir)
        .map_err(|e| format!("create user profile dir '{}': {e}", profile_dir.display()))?;
    let mut list = load_recent_companies_from(profile_dir);
    list.retain(|existing| !existing.file_path.eq_ignore_ascii_case(&entry.file_path));
    list.insert(0, entry);
    list.truncate(15);
    let pretty = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    atomic_write_string(&profile_dir.join(RECENT_FILE_NAME), &pretty)?;
    Ok(list)
}

pub fn remove_recent_company_in(
    profile_dir: &Path,
    file_path: &str,
) -> Result<Vec<RecentCompanyEntry>, String> {
    let mut list = load_recent_companies_from(profile_dir);
    list.retain(|existing| !existing.file_path.eq_ignore_ascii_case(file_path));
    if profile_dir.exists() {
        let pretty = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
        atomic_write_string(&profile_dir.join(RECENT_FILE_NAME), &pretty)?;
    }
    Ok(list)
}

pub fn load_current_user_recent_companies() -> Vec<RecentCompanyEntry> {
    let id = current_user_identity();
    load_recent_companies_from(Path::new(&id.profile_dir))
}

pub fn save_current_user_recent_company(
    entry: RecentCompanyEntry,
) -> Result<Vec<RecentCompanyEntry>, String> {
    let id = current_user_identity();
    save_recent_company_in(Path::new(&id.profile_dir), entry)
}

pub fn remove_current_user_recent_company(
    file_path: &str,
) -> Result<Vec<RecentCompanyEntry>, String> {
    let id = current_user_identity();
    remove_recent_company_in(Path::new(&id.profile_dir), file_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fossbooks_core::CompanyFileKind;

    #[test]
    fn dpapi_current_user_password_roundtrip() {
        let secret = "QbAdm1n!2026";
        let sealed = seal_user_password(secret).unwrap();
        assert!(!sealed.contains(secret));
        let back = unseal_user_password(&sealed).unwrap();
        assert_eq!(back, secret);
    }

    #[test]
    fn rds_users_have_isolated_recent_lists_and_credentials() {
        let root = std::env::temp_dir().join(format!("fb_rds_prof_{}", uuid::Uuid::new_v4()));
        let user_a_dir = root.join("CORP_alice");
        let user_b_dir = root.join("CORP_bob");

        let mut e_a = RecentCompanyEntry {
            company_name: "Alpha Distribution".into(),
            file_path: r"C:\Data\alpha.fbw".into(),
            kind: CompanyFileKind::UrdFbw,
            saved_username: Some("alice.admin".into()),
            save_login_enabled: true,
            sealed_password_b64: Some(seal_user_password("AlicePass!").unwrap()),
            ..Default::default()
        };
        save_recent_company_in(&user_a_dir, e_a.clone()).unwrap();

        e_a.saved_username = Some("bob.ops".into());
        e_a.company_name = "Beta Supply".into();
        e_a.file_path = r"C:\Data\beta.qbw".into();
        save_recent_company_in(&user_b_dir, e_a).unwrap();

        let list_a = load_recent_companies_from(&user_a_dir);
        let list_b = load_recent_companies_from(&user_b_dir);
        assert_eq!(list_a.len(), 1);
        assert_eq!(list_b.len(), 1);
        assert_eq!(list_a[0].saved_username.as_deref(), Some("alice.admin"));
        assert_eq!(list_b[0].saved_username.as_deref(), Some("bob.ops"));
        assert_ne!(list_a[0].file_path, list_b[0].file_path);

        let _ = fs::remove_dir_all(&root);
    }
}
