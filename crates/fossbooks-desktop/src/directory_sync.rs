use fossbooks_core::{DirectoryConfig, DirectoryUser, EntraAuthMode, IdentitySource};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn config_path() -> Option<PathBuf> {
    let base = std::env::var("LOCALAPPDATA").ok()?;
    Some(
        PathBuf::from(base)
            .join("FOSSBooks")
            .join("directory_config.json"),
    )
}

pub fn load_directory_config() -> DirectoryConfig {
    let Some(path) = config_path() else {
        return DirectoryConfig::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DirectoryConfig::default();
    };
    let mut cfg: DirectoryConfig = serde_json::from_str(&raw).unwrap_or_default();
    if let Some(enc) = cfg.entra_client_secret.strip_prefix("DPAPI:") {
        if let Ok(plain) = dpapi_unprotect(enc) {
            cfg.entra_client_secret = plain;
        }
    }
    if let Some(enc) = cfg.entra_refresh_token.strip_prefix("DPAPI:") {
        if let Ok(plain) = dpapi_unprotect(enc) {
            cfg.entra_refresh_token = plain;
        }
    }
    cfg
}

pub fn save_directory_config(cfg: &DirectoryConfig) -> Result<(), String> {
    let Some(path) = config_path() else {
        return Err("LOCALAPPDATA not set".into());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut to_store = cfg.clone();
    if !to_store.entra_client_secret.is_empty()
        && !to_store.entra_client_secret.starts_with("DPAPI:")
    {
        if let Ok(enc) = dpapi_protect(&to_store.entra_client_secret) {
            to_store.entra_client_secret = format!("DPAPI:{enc}");
        }
    }
    if !to_store.entra_refresh_token.is_empty()
        && !to_store.entra_refresh_token.starts_with("DPAPI:")
    {
        if let Ok(enc) = dpapi_protect(&to_store.entra_refresh_token) {
            to_store.entra_refresh_token = format!("DPAPI:{enc}");
        }
    }
    let json = serde_json::to_string_pretty(&to_store).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn run_hidden_powershell(script: &str) -> Result<String, String> {
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| format!("PowerShell launch failed: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(if stderr.is_empty() {
            format!("PowerShell exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(stdout)
}

#[cfg(windows)]
fn dpapi_protect(plain: &str) -> Result<String, String> {
    let escaped = plain.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Security; \
         $b = [Text.Encoding]::UTF8.GetBytes('{escaped}'); \
         $p = [System.Security.Cryptography.ProtectedData]::Protect($b, $null, 'CurrentUser'); \
         [Convert]::ToBase64String($p)"
    );
    run_hidden_powershell(&script)
}

#[cfg(not(windows))]
fn dpapi_protect(plain: &str) -> Result<String, String> {
    Ok(plain.to_string())
}

#[cfg(windows)]
fn dpapi_unprotect(b64: &str) -> Result<String, String> {
    let escaped = b64.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Security; \
         $p = [Convert]::FromBase64String('{escaped}'); \
         $b = [System.Security.Cryptography.ProtectedData]::Unprotect($p, $null, 'CurrentUser'); \
         [Text.Encoding]::UTF8.GetString($b)"
    );
    run_hidden_powershell(&script)
}

#[cfg(not(windows))]
fn dpapi_unprotect(b64: &str) -> Result<String, String> {
    Ok(b64.to_string())
}

pub fn sync_local_ad(cfg: &DirectoryConfig) -> Result<Vec<DirectoryUser>, String> {
    if !cfg.ad_enabled {
        return Ok(Vec::new());
    }
    let ldap_target = match (cfg.ad_dc_host.trim(), cfg.ad_base_dn.trim()) {
        ("", "") => String::new(),
        ("", base) => format!("LDAP://{base}"),
        (dc, "") => format!("LDAP://{dc}"),
        (dc, base) => format!("LDAP://{dc}/{base}"),
    }
    .replace('\'', "''");

    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $root = if ('{ldap_target}' -ne '') {{ New-Object System.DirectoryServices.DirectoryEntry('{ldap_target}') }} else {{ [ADSI]'' }}; \
         $s = New-Object System.DirectoryServices.DirectorySearcher($root); \
         $s.Filter = '(&(objectCategory=person)(objectClass=user))'; \
         $s.PageSize = 500; \
         foreach ($p in @('samaccountname','displayname','mail','telephonenumber','title','department','userprincipalname','useraccountcontrol')) {{ $null = $s.PropertiesToLoad.Add($p) }}; \
         $res = @(); \
         foreach ($r in $s.FindAll()) {{ \
           $pr = $r.Properties; \
           $uac = if ($pr['useraccountcontrol'].Count -gt 0) {{ [int]$pr['useraccountcontrol'][0] }} else {{ 0 }}; \
           $res += [pscustomobject]@{{ \
             sam = if ($pr['samaccountname'].Count -gt 0) {{ [string]$pr['samaccountname'][0] }} else {{ '' }}; \
             name = if ($pr['displayname'].Count -gt 0) {{ [string]$pr['displayname'][0] }} else {{ '' }}; \
             mail = if ($pr['mail'].Count -gt 0) {{ [string]$pr['mail'][0] }} else {{ '' }}; \
             upn = if ($pr['userprincipalname'].Count -gt 0) {{ [string]$pr['userprincipalname'][0] }} else {{ '' }}; \
             phone = if ($pr['telephonenumber'].Count -gt 0) {{ [string]$pr['telephonenumber'][0] }} else {{ '' }}; \
             title = if ($pr['title'].Count -gt 0) {{ [string]$pr['title'][0] }} else {{ '' }}; \
             dept = if ($pr['department'].Count -gt 0) {{ [string]$pr['department'][0] }} else {{ '' }}; \
             active = (($uac -band 2) -eq 0); \
           }}; \
         }}; \
         $res | ConvertTo-Json -Compress"
    );

    let out = run_hidden_powershell(&script)?;
    if out.is_empty() || out == "null" {
        return Ok(Vec::new());
    }
    let val: Value = serde_json::from_str(&out).map_err(|e| format!("AD JSON parse: {e}"))?;
    let items = if let Some(arr) = val.as_array() {
        arr.clone()
    } else if val.is_object() {
        vec![val]
    } else {
        Vec::new()
    };

    let mut users = Vec::new();
    for v in items {
        let sam = str_field(&v, "sam");
        if sam.is_empty() || sam.ends_with('$') {
            continue;
        }
        let disp = str_field(&v, "name");
        let mail = str_field(&v, "mail");
        let upn = str_field(&v, "upn");
        let email = if !mail.is_empty() { mail } else { upn };
        let display_name = if disp.is_empty() { sam.clone() } else { disp };
        users.push(DirectoryUser {
            id: format!("ad-{}", sam.to_ascii_lowercase()),
            display_name: display_name.clone(),
            sam_account: sam.clone(),
            upn_email: email,
            qb_username: String::new(),
            rep_initials: compute_initials(&display_name),
            phone: str_field(&v, "phone"),
            department: str_field(&v, "dept"),
            title: str_field(&v, "title"),
            workstation: String::new(),
            sources: vec![IdentitySource::LocalActiveDirectory],
            is_active: v.get("active").and_then(|x| x.as_bool()).unwrap_or(true),
            is_sales_rep: false,
            can_email_invoices: true,
        });
    }
    Ok(users)
}

fn base64_url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

fn base64_std_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn url_pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn url_pct_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                bytes.push(b);
                i += 3;
                continue;
            }
        } else if raw[i] == b'+' {
            bytes.push(b' ');
            i += 1;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn generate_pkce_pair() -> (String, String) {
    let mut raw = Vec::with_capacity(32);
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let verifier = base64_url_encode(&raw);
    let challenge = base64_url_encode(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

pub fn build_authorize_url(
    tenant: &str,
    client_id: &str,
    redirect_uri: &str,
    scopes: &str,
    challenge: &str,
    state: &str,
) -> String {
    format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize?client_id={}&response_type=code&redirect_uri={}&response_mode=query&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
        url_pct_encode(tenant.trim()),
        url_pct_encode(client_id.trim()),
        url_pct_encode(redirect_uri),
        url_pct_encode(scopes.trim()),
        url_pct_encode(state),
        url_pct_encode(challenge),
    )
}

pub fn parse_oauth_callback_query(request_line: &str) -> Result<(String, String), String> {
    let path = request_line.split_whitespace().nth(1).unwrap_or("");
    let query = path.split_once('?').map(|x| x.1).unwrap_or("");
    let mut code = String::new();
    let mut state = String::new();
    let mut err_desc = String::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "code" => code = url_pct_decode(v),
                "state" => state = url_pct_decode(v),
                "error_description" | "error" => {
                    let dec = url_pct_decode(v);
                    if !dec.is_empty() {
                        err_desc = dec;
                    }
                }
                _ => {}
            }
        }
    }
    if !err_desc.is_empty() {
        return Err(err_desc);
    }
    if code.is_empty() {
        return Err("Missing authorization code in callback".into());
    }
    Ok((code, state))
}

pub fn run_entra_oauth_pkce_login(cfg: &mut DirectoryConfig) -> Result<String, String> {
    let tenant = if cfg.entra_tenant_id.trim().is_empty() {
        "organizations".to_string()
    } else {
        cfg.entra_tenant_id.trim().to_string()
    };
    let client_id = cfg.entra_client_id.trim().to_string();
    if client_id.is_empty() {
        return Err("Enter your Entra Public Client / App Registration Client ID first (allow http://127.0.0.1 redirect URI).".into());
    }
    let scopes = if cfg.entra_scopes.trim().is_empty() {
        "openid profile email offline_access User.Read User.ReadBasic.All Mail.ReadWrite"
    } else {
        cfg.entra_scopes.trim()
    };

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Bind loopback: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Nonblocking loopback: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let (verifier, challenge) = generate_pkce_pair();
    let state = uuid::Uuid::new_v4().to_string();
    let auth_url = build_authorize_url(&tenant, &client_id, &redirect_uri, scopes, &challenge, &state);

    #[cfg(windows)]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", &auth_url]).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(&auth_url).spawn();
    }

    let deadline = Instant::now() + Duration::from_secs(90);
    let mut code = None;
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                match parse_oauth_callback_query(first_line) {
                    Ok((c, got_state)) if got_state == state => {
                        let body = "<html><body style='font-family:Segoe UI,sans-serif;padding:32px'><h2>FOSSBooks 27 Signed In</h2><p>Per-user delegated Microsoft 365 authorization succeeded. You may close this browser tab.</p></body></html>";
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                        let _ = stream.write_all(resp.as_bytes());
                        code = Some(c);
                        break;
                    }
                    Ok(_) => {
                        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\nState mismatch");
                        return Err("OAuth state mismatch".into());
                    }
                    Err(e) => {
                        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\nOAuth error");
                        return Err(e);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => return Err(format!("OAuth accept failed: {e}")),
        }
    }

    let auth_code = code.ok_or_else(|| "Timed out waiting 90s for Microsoft browser sign-in".to_string())?;
    let t_e = tenant.replace('\'', "''");
    let cid_e = client_id.replace('\'', "''");
    let red_e = redirect_uri.replace('\'', "''");
    let code_e = auth_code.replace('\'', "''");
    let ver_e = verifier.replace('\'', "''");
    let scp_e = scopes.replace('\'', "''");

    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $tok = Invoke-RestMethod -Method Post -Uri 'https://login.microsoftonline.com/{t_e}/oauth2/v2.0/token' -Body @{{ \
           client_id = '{cid_e}'; scope = '{scp_e}'; code = '{code_e}'; redirect_uri = '{red_e}'; grant_type = 'authorization_code'; code_verifier = '{ver_e}' \
         }}; \
         $me = Invoke-RestMethod -Uri 'https://graph.microsoft.com/v1.0/me' -Headers @{{ Authorization = 'Bearer ' + $tok.access_token }}; \
         [pscustomobject]@{{ refresh_token = $tok.refresh_token; upn = $me.userPrincipalName; name = $me.displayName }} | ConvertTo-Json -Compress"
    );
    let out = run_hidden_powershell(&script)?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("Token parse: {e}"))?;
    let rt = str_field(&v, "refresh_token");
    let upn = str_field(&v, "upn");
    if rt.is_empty() || upn.is_empty() {
        return Err("Entra token exchange did not return refresh_token and UPN".into());
    }
    cfg.entra_auth_mode = EntraAuthMode::DelegatedOAuthPkce;
    cfg.entra_enabled = true;
    cfg.entra_signed_in_user = upn.clone();
    cfg.entra_refresh_token = rt;
    if cfg.o365_sender_upn.trim().is_empty() {
        cfg.o365_sender_upn = upn.clone();
    }
    save_directory_config(cfg)?;
    Ok(format!("Signed in via OAuth 2.0 + PKCE as {upn}"))
}

fn acquire_entra_token(cfg: &DirectoryConfig) -> Result<String, String> {
    let tenant = if cfg.entra_tenant_id.trim().is_empty() {
        "organizations".to_string()
    } else {
        cfg.entra_tenant_id.trim().to_string()
    }
    .replace('\'', "''");
    let client_id = cfg.entra_client_id.trim().replace('\'', "''");
    if client_id.is_empty() {
        return Err("Entra Client ID is required".into());
    }

    if cfg.entra_auth_mode == EntraAuthMode::DelegatedOAuthPkce {
        if cfg.entra_refresh_token.trim().is_empty() {
            return Err("Not signed in with Microsoft yet. Click 'Sign in with Microsoft (PKCE)' first.".into());
        }
        let rt = cfg.entra_refresh_token.trim().replace('\'', "''");
        let scp = cfg.entra_scopes.trim().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $tok = Invoke-RestMethod -Method Post -Uri 'https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token' -Body @{{ \
               client_id = '{client_id}'; scope = '{scp}'; refresh_token = '{rt}'; grant_type = 'refresh_token' \
             }}; \
             $tok.access_token"
        );
        run_hidden_powershell(&script)
    } else {
        if cfg.entra_client_secret.trim().is_empty() {
            return Err("Entra Client Secret is required for App Client Secret mode".into());
        }
        let secret = cfg.entra_client_secret.trim().replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $tok = Invoke-RestMethod -Method Post -Uri 'https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token' -Body @{{ \
               client_id = '{client_id}'; scope = 'https://graph.microsoft.com/.default'; client_secret = '{secret}'; grant_type = 'client_credentials' \
             }}; \
             $tok.access_token"
        );
        run_hidden_powershell(&script)
    }
}

pub fn sync_entra_id(cfg: &DirectoryConfig) -> Result<Vec<DirectoryUser>, String> {
    if !cfg.entra_enabled {
        return Ok(Vec::new());
    }
    let token = acquire_entra_token(cfg)?;
    let tok_e = token.trim().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $hdr = @{{ Authorization = 'Bearer {tok_e}' }}; \
         $resp = Invoke-RestMethod -Uri 'https://graph.microsoft.com/v1.0/users?$top=250&$select=id,displayName,userPrincipalName,mail,businessPhones,jobTitle,department' -Headers $hdr; \
         $resp.value | ConvertTo-Json -Depth 4 -Compress"
    );

    let out = run_hidden_powershell(&script)?;
    if out.is_empty() || out == "null" {
        return Ok(Vec::new());
    }
    let val: Value = serde_json::from_str(&out).map_err(|e| format!("Graph JSON parse: {e}"))?;
    let items = if let Some(arr) = val.as_array() {
        arr.clone()
    } else if val.is_object() {
        vec![val]
    } else {
        Vec::new()
    };

    let mut users = Vec::new();
    for v in items {
        let upn = str_field(&v, "userPrincipalName");
        let mail = str_field(&v, "mail");
        let email = if !mail.is_empty() { mail } else { upn.clone() };
        let disp = str_field(&v, "displayName");
        let sam = email.split('@').next().unwrap_or("").to_string();
        let phone = v
            .get("businessPhones")
            .and_then(|p| p.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        users.push(DirectoryUser {
            id: format!("entra-{}", str_field(&v, "id")),
            display_name: if disp.is_empty() { upn } else { disp.clone() },
            sam_account: sam,
            upn_email: email,
            qb_username: String::new(),
            rep_initials: compute_initials(&disp),
            phone,
            department: str_field(&v, "department"),
            title: str_field(&v, "jobTitle"),
            workstation: String::new(),
            sources: vec![IdentitySource::AzureAdEntraId],
            is_active: v
                .get("accountEnabled")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            is_sales_rep: false,
            can_email_invoices: true,
        });
    }
    Ok(users)
}

pub fn merge_directory_users(
    qb_users: Vec<DirectoryUser>,
    ad_users: Vec<DirectoryUser>,
    entra_users: Vec<DirectoryUser>,
) -> Vec<DirectoryUser> {
    let mut map: BTreeMap<String, DirectoryUser> = BTreeMap::new();

    for u in qb_users.into_iter().chain(ad_users).chain(entra_users) {
        let key = normalize_user_key(&u);
        if let Some(existing) = map.get_mut(&key) {
            for s in u.sources {
                if !existing.sources.contains(&s) {
                    existing.sources.push(s);
                }
            }
            if !existing.sources.contains(&IdentitySource::Merged) && existing.sources.len() > 1 {
                existing.sources.push(IdentitySource::Merged);
            }
            if existing.display_name == existing.rep_initials && !u.display_name.is_empty() {
                existing.display_name = u.display_name;
            }
            if existing.sam_account.is_empty() && !u.sam_account.is_empty() {
                existing.sam_account = u.sam_account;
            }
            if existing.upn_email.is_empty() && !u.upn_email.is_empty() {
                existing.upn_email = u.upn_email;
            }
            if existing.qb_username.is_empty() && !u.qb_username.is_empty() {
                existing.qb_username = u.qb_username;
            }
            if existing.rep_initials.is_empty() && !u.rep_initials.is_empty() {
                existing.rep_initials = u.rep_initials;
            }
            if existing.phone.is_empty() && !u.phone.is_empty() {
                existing.phone = u.phone;
            }
            if existing.department.is_empty() && !u.department.is_empty() {
                existing.department = u.department;
            }
            if existing.title.is_empty() && !u.title.is_empty() {
                existing.title = u.title;
            }
            if existing.workstation.is_empty() && !u.workstation.is_empty() {
                existing.workstation = u.workstation;
            }
            existing.is_sales_rep |= u.is_sales_rep;
            existing.is_active |= u.is_active;
        } else {
            map.insert(key, u);
        }
    }

    let mut out: Vec<DirectoryUser> = map.into_values().collect();
    out.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    out
}

fn normalize_user_key(u: &DirectoryUser) -> String {
    let email_local = u
        .upn_email
        .split('@')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !email_local.is_empty() {
        return email_local;
    }
    let sam = u.sam_account.trim().to_ascii_lowercase();
    if !sam.is_empty() {
        return sam;
    }
    let qb = u.qb_username.trim().to_ascii_lowercase();
    if !qb.is_empty() {
        return qb;
    }
    u.display_name.trim().to_ascii_lowercase()
}

pub fn open_outlook_draft(
    to: &str,
    subject: &str,
    body: &str,
    attachment_path: Option<&Path>,
) -> Result<String, String> {
    let to_e = to.replace('\'', "''");
    let subj_e = subject.replace('\'', "''");
    let body_e = body.replace('\'', "''");
    let attach_cmd = match attachment_path {
        Some(p) if p.exists() => {
            let pe = p.to_string_lossy().replace('\'', "''");
            format!("$mail.Attachments.Add('{pe}') | Out-Null; ")
        }
        _ => String::new(),
    };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $ol = New-Object -ComObject Outlook.Application; \
         $mail = $ol.CreateItem(0); \
         $mail.To = '{to_e}'; \
         $mail.Subject = '{subj_e}'; \
         $mail.Body = '{body_e}'; \
         {attach_cmd}\
         $mail.Display(); \
         'OK'"
    );
    run_hidden_powershell(&script)?;
    Ok(format!("Opened editable Outlook draft to {to}"))
}

pub fn send_email_via_graph(
    cfg: &DirectoryConfig,
    to: &str,
    subject: &str,
    body: &str,
    attachment_path: Option<&Path>,
) -> Result<String, String> {
    let token = acquire_entra_token(cfg)?;
    let tok_e = token.trim().replace('\'', "''");

    let mut attachments = Vec::new();
    if let Some(p) = attachment_path {
        if let Ok(bytes) = std::fs::read(p) {
            let fname = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("document.pdf");
            attachments.push(serde_json::json!({
                "@odata.type": "#microsoft.graph.fileAttachment",
                "name": fname,
                "contentType": "application/pdf",
                "contentBytes": base64_std_encode(&bytes),
            }));
        }
    }

    let mut msg_obj = serde_json::json!({
        "subject": subject,
        "body": { "contentType": "Text", "content": body },
        "toRecipients": [{ "emailAddress": { "address": to } }]
    });
    if !attachments.is_empty() {
        msg_obj["attachments"] = serde_json::Value::Array(attachments);
    }

    if cfg.entra_auth_mode == EntraAuthMode::DelegatedOAuthPkce {
        let who = if cfg.entra_signed_in_user.is_empty() {
            "signed-in user"
        } else {
            cfg.entra_signed_in_user.as_str()
        };
        if cfg.entra_allow_direct_send {
            let payload = serde_json::json!({
                "message": msg_obj,
                "saveToSentItems": true
            })
            .to_string()
            .replace('\'', "''");
            let script = format!(
                "$ErrorActionPreference = 'Stop'; \
                 $hdr = @{{ Authorization = 'Bearer {tok_e}'; 'Content-Type' = 'application/json' }}; \
                 Invoke-RestMethod -Method Post -Uri 'https://graph.microsoft.com/v1.0/me/sendMail' -Headers $hdr -Body '{payload}' | Out-Null; \
                 'SENT'"
            );
            run_hidden_powershell(&script)?;
            Ok(format!("Sent via per-user M365 Graph (/me/sendMail) as {who} -> {to}"))
        } else {
            let payload = msg_obj.to_string().replace('\'', "''");
            let script = format!(
                "$ErrorActionPreference = 'Stop'; \
                 $hdr = @{{ Authorization = 'Bearer {tok_e}'; 'Content-Type' = 'application/json' }}; \
                 Invoke-RestMethod -Method Post -Uri 'https://graph.microsoft.com/v1.0/me/messages' -Headers $hdr -Body '{payload}' | Out-Null; \
                 'DRAFT'"
            );
            run_hidden_powershell(&script)?;
            Ok(format!("Created editable M365 Draft in {who}'s mailbox for {to}"))
        }
    } else {
        if cfg.o365_sender_upn.trim().is_empty() {
            return Err("O365 Sender UPN is required in App Secret mode".into());
        }
        let sender = cfg.o365_sender_upn.trim().replace('\'', "''");
        let payload = serde_json::json!({
            "message": msg_obj,
            "saveToSentItems": true
        })
        .to_string()
        .replace('\'', "''");
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $hdr = @{{ Authorization = 'Bearer {tok_e}'; 'Content-Type' = 'application/json' }}; \
             Invoke-RestMethod -Method Post -Uri 'https://graph.microsoft.com/v1.0/users/{sender}/sendMail' -Headers $hdr -Body '{payload}' | Out-Null; \
             'SENT'"
        );
        run_hidden_powershell(&script)?;
        Ok(format!("Sent via M365 Graph from {sender} to {to}"))
    }
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn compute_initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .take(3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_pair_and_callback_parse() {
        let (ver, chal) = generate_pkce_pair();
        assert!(ver.len() >= 43);
        assert!(chal.len() >= 43);
        assert_ne!(ver, chal);

        let url = build_authorize_url(
            "common",
            "client-123",
            "http://127.0.0.1:49999/callback",
            "User.Read Mail.ReadWrite",
            &chal,
            "st-99",
        );
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=st-99"));

        let (code, state) =
            parse_oauth_callback_query("GET /callback?code=abc%2B123&state=st-99 HTTP/1.1")
                .unwrap();
        assert_eq!(code, "abc+123");
        assert_eq!(state, "st-99");
    }
}
