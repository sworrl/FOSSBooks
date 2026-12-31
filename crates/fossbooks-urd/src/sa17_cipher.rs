use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// SQL Anywhere 17 page header & obfuscation metadata parsed from Page 0.
#[derive(Debug, Clone, Copy)]
pub struct Sa17HeaderInfo {
    pub page_size: usize,
    pub simple_key: u32,
    pub db_iv0: u32,
    pub enc_type: u8,
    pub enc_enabled: u8,
}

impl Sa17HeaderInfo {
    /// Parses Page 0 bytes into SQL Anywhere 17 page cipher parameters.
    pub fn parse(pg0: &[u8]) -> Result<Self, String> {
        if pg0.len() < 512 {
            return Err(format!("page 0 too short ({} bytes)", pg0.len()));
        }
        let pow = u16::from_le_bytes([pg0[0x1a], pg0[0x1b]]);
        if !(9..=15).contains(&pow) {
            return Err(format!("unsupported SA17 page_size power 2^{pow}"));
        }
        let page_size = 1usize << pow;
        let simple_key = u32::from_le_bytes([pg0[0x2a], pg0[0x2b], pg0[0x2c], pg0[0x2d]]);
        let db_iv0 = u32::from_le_bytes([pg0[0x6c], pg0[0x6d], pg0[0x6e], pg0[0x6f]]);
        let enc_type = pg0[0xec];
        let enc_enabled = pg0[0xee];
        Ok(Self {
            page_size,
            simple_key,
            db_iv0,
            enc_type,
            enc_enabled,
        })
    }

    /// Returns true if Simple Obfuscation (`enc_type == 1`) is active for this database.
    pub fn is_simple_obfuscation(&self) -> bool {
        self.enc_type == 1
    }

    /// Deobfuscates a raw on-disk SQL Anywhere 17 page into its logical in-memory layout
    /// (including Sector 7 with the 16-byte trailer preserved, and the 12-byte header/trailer swap).
    pub fn decode_page(&self, raw: &[u8], page_no: u32) -> Result<Vec<u8>, String> {
        if raw.len() != self.page_size {
            return Err(format!(
                "page {page_no} length mismatch: expected {}, got {}",
                self.page_size,
                raw.len()
            ));
        }
        let mut p = raw.to_vec();
        if page_no == 0 || p.iter().all(|&b| b == 0) {
            return Ok(p);
        }
        let ps = self.page_size;
        let tr_flags = p[ps - 0x0e];
        if self.enc_type == 1 && (self.enc_enabled == 1 || (tr_flags & 0x04) != 0) {
            let iv0 = if (tr_flags & 0x40) != 0 {
                self.db_iv0 ^ page_no
            } else {
                page_no
            };
            let base_key = self.simple_key.wrapping_add(iv0);
            let sectors = ps / 512;
            for si in 0..sectors {
                let skip_tail = if si == sectors - 1 { 16 } else { 0 };
                let key = base_key.wrapping_add(si as u32);
                sa17_scramble_u32(&mut p[si * 512..(si + 1) * 512], 0, skip_tail, key, true);
            }
        }
        swap_sa17_header_trailer(&mut p);
        Ok(p)
    }

    /// Re-obfuscates a logical SQL Anywhere 17 page back into on-disk format and stamps CRC32.
    pub fn encode_page(&self, logical: &[u8], page_no: u32) -> Result<Vec<u8>, String> {
        if logical.len() != self.page_size {
            return Err(format!(
                "page {page_no} length mismatch: expected {}, got {}",
                self.page_size,
                logical.len()
            ));
        }
        let mut p = logical.to_vec();
        if page_no == 0 {
            stamp_raw_page_crc(&mut p);
            return Ok(p);
        }
        let ps = self.page_size;
        swap_sa17_header_trailer(&mut p);
        let tr_flags = p[ps - 0x0e];
        if self.enc_type == 1 && (self.enc_enabled == 1 || (tr_flags & 0x04) != 0) {
            let iv0 = if (tr_flags & 0x40) != 0 {
                self.db_iv0 ^ page_no
            } else {
                page_no
            };
            let base_key = self.simple_key.wrapping_add(iv0);
            let sectors = ps / 512;
            for si in 0..sectors {
                let skip_tail = if si == sectors - 1 { 16 } else { 0 };
                let key = base_key.wrapping_add(si as u32);
                sa17_scramble_u32(&mut p[si * 512..(si + 1) * 512], 0, skip_tail, key, false);
            }
        }
        stamp_raw_page_crc(&mut p);
        Ok(p)
    }
}

/// Decoded SQL Anywhere 17 slotted page (`page_kind == 0x04`).
#[derive(Debug, Clone)]
pub struct Sa17SlottedPage {
    pub page_no: u32,
    pub page_kind: u8,
    pub free_offset: u16,
    pub slot_count: u16,
    pub table_id: u32,
    /// Slot-indexed row payloads (preserving exact slot indices for out-of-row RID pointers).
    pub slots: Vec<Option<Vec<u8>>>,
}

/// Parses an already-decoded SA17 slotted data page (`page[0x10] == 0x04`).
pub fn parse_sa17_slotted_rows(dec: &[u8]) -> Option<Sa17SlottedPage> {
    let ps = dec.len();
    if ps < 512 || dec[0x10] != 0x04 {
        return None;
    }
    let page_no = u32::from_le_bytes([dec[0], dec[1], dec[2], dec[3]]);
    let free_offset = u16::from_le_bytes([dec[0x14], dec[0x15]]);
    let slot_count = u16::from_le_bytes([dec[0x16], dec[0x17]]);
    let table_id = u32::from_le_bytes([dec[0x18], dec[0x19], dec[0x1a], dec[0x1b]]);

    let dir_end = 0x1cusize.checked_add(2 * slot_count as usize)?;
    if dir_end > ps.saturating_sub(4) {
        return None;
    }

    let mut slots = Vec::with_capacity(slot_count as usize);
    for i in 0..slot_count as usize {
        let off = u16::from_le_bytes([dec[0x1c + 2 * i], dec[0x1c + 2 * i + 1]]);
        if off == 0 {
            slots.push(None);
            continue;
        }
        let pos = 0x1cusize + off as usize;
        if pos + 2 > ps {
            slots.push(None);
            continue;
        }
        let rlen = u16::from_le_bytes([dec[pos], dec[pos + 1]]) as usize;
        if rlen == 0 || pos + rlen > ps {
            slots.push(None);
            continue;
        }
        slots.push(Some(dec[pos..pos + rlen].to_vec()));
    }

    Some(Sa17SlottedPage {
        page_no,
        page_kind: dec[0x10],
        free_offset,
        slot_count,
        table_id,
        slots,
    })
}

/// IEEE 802.3 CRC-32 (`0xEDB88320`) matching SQL Anywhere 17 page integrity trailers.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

/// Verifies the trailing 4-byte CRC-32 on a raw on-disk SA17 page.
pub fn verify_raw_page_crc(raw: &[u8]) -> bool {
    if raw.len() < 8 {
        return false;
    }
    let split = raw.len() - 4;
    let stored = u32::from_le_bytes([raw[split], raw[split + 1], raw[split + 2], raw[split + 3]]);
    crc32_ieee(&raw[..split]) == stored
}

/// Writes the trailing 4-byte CRC-32 onto a raw SA17 page buffer.
pub fn stamp_raw_page_crc(raw: &mut [u8]) {
    if raw.len() < 8 {
        return;
    }
    let split = raw.len() - 4;
    let crc = crc32_ieee(&raw[..split]);
    raw[split..].copy_from_slice(&crc.to_le_bytes());
}

/// Exact SQL Anywhere 17 Simple Obfuscation permutation + additive cipher (`dbserv17.dll` `0x2075fcb0`).
/// Explicit unsigned key + `decrypt` direction avoids sign-bit inversion when `key >= 0x8000_0000`.
pub fn sa17_scramble_u32(
    buf: &mut [u8],
    skip_head: usize,
    skip_tail: usize,
    k: u32,
    decrypt: bool,
) {
    let size = buf.len();
    if size == 0 || !size.is_power_of_two() || skip_head + skip_tail >= size {
        return;
    }
    let mut bl = (k & 0xFF) as u8;
    let bpl = (((k >> 8) & 0xFF) | 1) as u8;
    let mut stride = ((((k >> 16) + bl as u32) & 0xFFFF) | 1) as u16;

    if decrypt {
        let r9 = skip_head + skip_tail;
        stride = stride.wrapping_neg();
        let cl: u8 = if size < 0x100 {
            (r9 as u8).wrapping_add(1).wrapping_add(size as u8)
        } else {
            ((r9 + 1).max(1)) as u8
        };
        bl = bpl.wrapping_mul(cl).wrapping_sub(bl);
    }

    let stride_s = stride as i16 as isize;
    let mask = (size - 1) as isize;
    let last = (size - 1 - skip_tail) as isize;
    let skip_head_i = skip_head as isize;
    let count = size - skip_head - skip_tail;

    let mut rdi = skip_head_i;
    let saved = buf[rdi as usize];
    for _ in 0..count - 1 {
        let mut rax = (rdi + stride_s) & mask;
        while rax < skip_head_i || rax > last {
            rax = (rax + stride_s) & mask;
        }
        buf[rdi as usize] = buf[rax as usize].wrapping_add(bl);
        bl = bl.wrapping_add(bpl);
        rdi = rax;
    }
    buf[rdi as usize] = saved.wrapping_add(bl);
}

/// Legacy signed-key wrapper around `sa17_scramble_u32`.
/// Positive `key` obfuscates (write path); negative `key` deobfuscates (read path).
pub fn sa17_scramble(buf: &mut [u8], skip_head: usize, skip_tail: usize, key: i32) {
    sa17_scramble_u32(buf, skip_head, skip_tail, key.unsigned_abs(), key < 0);
}

/// Swaps the 12 header/trailer bytes (`0x06..0x10` <-> `ps-0x0e..ps-0x04` and `0x12..0x14` <-> `ps-0x10..ps-0x0e`).
pub fn swap_sa17_header_trailer(page: &mut [u8]) {
    let ps = page.len();
    if ps < 0x24 {
        return;
    }
    for i in 0..10 {
        page.swap(0x06 + i, ps - 0x0e + i);
    }
    for i in 0..2 {
        page.swap(0x12 + i, ps - 0x10 + i);
    }
}

/// Encodes a QuickBooks username using `DatabaseManager.DLL` `EncodeUserName` (lowercase `%02x` hex of UTF-8 bytes).
pub fn encode_qb_username(username: &str) -> String {
    hex::encode(username.as_bytes())
}

/// Decodes a hex-encoded QuickBooks `ISYSUSER.user_name` back to UTF-8 if valid.
pub fn decode_qb_username(db_username: &str) -> Option<String> {
    let s = db_username.trim();
    if s.len() < 2
        || !s.len().is_multiple_of(2)
        || !s.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = hex::decode(s).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.is_empty() || decoded.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(decoded)
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn sa17_hash_step(seed: u8) -> usize {
    let mut step = seed as u32;
    while gcd_u32(step, 35) != 1 {
        step += 1;
    }
    step as usize
}

/// Unpacks a 37-byte SQL Anywhere 17 `ISYSUSER.password` SHA-256 blob (`[0x01, p0..p35]`).
pub fn unpack_sa17_password_blob(blob: &[u8]) -> Option<([u8; 32], u32)> {
    if blob.len() != 37 || blob[0] != 0x01 {
        return None;
    }
    let p = &blob[1..37];
    let mut digest = [0u8; 32];
    digest[0] = p[0];
    let step = sa17_hash_step(p[0]);
    let mut pos = step;
    for byte in &mut digest[1..32] {
        *byte = p[1 + (pos % 35)];
        pos += step;
    }
    let mut salt_bytes = [0u8; 4];
    for sb in &mut salt_bytes {
        *sb = p[1 + (pos % 35)];
        pos += step;
    }
    let salt = u32::from_le_bytes(salt_bytes);
    Some((digest, salt))
}

/// Packs `(db_user, raw_password, salt)` into a 37-byte SQL Anywhere 17 `ISYSUSER.password` SHA-256 blob.
pub fn pack_sa17_password_blob(db_user: &str, password: &str, salt: u32) -> [u8; 37] {
    let input = format!("{}{}{}", db_user.to_ascii_lowercase(), password, salt);
    let digest: [u8; 32] = Sha256::digest(input.as_bytes()).into();
    let salt_bytes = salt.to_le_bytes();

    let mut out = [0u8; 37];
    out[0] = 0x01;
    let p = &mut out[1..37];
    p[0] = digest[0];
    let step = sa17_hash_step(digest[0]);
    let mut pos = step;
    for &b in &digest[1..32] {
        p[1 + (pos % 35)] = b;
        pos += step;
    }
    for &sb in &salt_bytes {
        p[1 + (pos % 35)] = sb;
        pos += step;
    }
    out
}

/// Verifies a plaintext password against a 37-byte SA17 SHA-256 `ISYSUSER.password` blob.
pub fn verify_sa17_password(db_user: &str, password: &str, blob: &[u8]) -> bool {
    let Some((expected_digest, salt)) = unpack_sa17_password_blob(blob) else {
        return false;
    };
    let input = format!("{}{}{}", db_user.to_ascii_lowercase(), password, salt);
    let computed: [u8; 32] = Sha256::digest(input.as_bytes()).into();
    bool::from(computed.ct_eq(&expected_digest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn sa17_scramble_roundtrip_sectors_and_skip_tail() {
        let mut original = [0u8; 512];
        for (i, b) in original.iter_mut().enumerate() {
            *b = ((i * 37) ^ 0x5A) as u8;
        }
        // Preserve trailing 16 bytes for skip_tail=16 test
        let trailer = original[496..512].to_vec();
        for key in [
            0u32,
            1u32,
            0x0EBA_D411u32,
            0x1234_5678u32,
            0x00FF_0100u32,
            0x8000_0000u32,
            0xDEAD_BEEFu32,
            0xFFFF_FFFFu32,
        ] {
            for skip_tail in [0usize, 16usize] {
                let mut buf = original;
                sa17_scramble_u32(&mut buf, 0, skip_tail, key, false);
                assert_ne!(buf, original, "expected scramble to mutate buffer");
                if skip_tail == 16 {
                    assert_eq!(&buf[496..512], trailer.as_slice());
                }
                sa17_scramble_u32(&mut buf, 0, skip_tail, key, true);
                assert_eq!(buf, original, "roundtrip failed for key=0x{key:08x} skip_tail={skip_tail}");
            }
        }
    }

    #[test]
    fn sa17_password_hash_pack_unpack_and_verify() {
        let admin_hex = encode_qb_username("Admin");
        assert_eq!(admin_hex, "41646d696e");
        assert_eq!(decode_qb_username(&admin_hex).as_deref(), Some("Admin"));
        assert_eq!(decode_qb_username("DBA"), None);

        let cases = [
            ("41646d696e", "T3st!P@ssword\"2026", 0x9F12_3456u32),
            ("DBA", "sql", 123_456_789u32),
            ("616c65782e6d", "", 42u32),
        ];
        for (db_user, pw, salt) in cases {
            let blob = pack_sa17_password_blob(db_user, pw, salt);
            assert_eq!(blob[0], 0x01);
            let (_, unpacked_salt) = unpack_sa17_password_blob(&blob).expect("unpack");
            assert_eq!(unpacked_salt, salt);
            assert!(verify_sa17_password(db_user, pw, &blob));
            assert!(verify_sa17_password(&db_user.to_ascii_uppercase(), pw, &blob));
            assert!(!verify_sa17_password(db_user, "wrong-password", &blob));
            assert!(!verify_sa17_password("other_user", pw, &blob));
        }
    }

    #[test]
    fn env_qbw_bit_exact_cipher_and_crc_roundtrip() {
        let Ok(path_str) = std::env::var("FOSSBOOKS_TEST_QBW") else {
            return;
        };
        let mut file = std::fs::File::open(Path::new(&path_str)).expect("open test qbw");
        use std::io::{Read, Seek, SeekFrom};
        let mut pg0 = vec![0u8; 4096];
        file.read_exact(&mut pg0).expect("read pg0");
        let hdr = Sa17HeaderInfo::parse(&pg0).expect("parse pg0");
        assert_eq!(hdr.page_size, 4096);
        assert!(hdr.is_simple_obfuscation());

        for pn in [1u32, 37, 95, 96, 452, 600] {
            file.seek(SeekFrom::Start(pn as u64 * 4096)).expect("seek");
            let mut raw = vec![0u8; 4096];
            file.read_exact(&mut raw).expect("read page");
            assert!(verify_raw_page_crc(&raw), "CRC check failed on page {pn}");
            let dec = hdr.decode_page(&raw, pn).expect("decode");
            let dec_pn = u32::from_le_bytes([dec[0], dec[1], dec[2], dec[3]]);
            assert_eq!(dec_pn, pn, "decoded page number mismatch on page {pn}");
            let re_enc = hdr.encode_page(&dec, pn).expect("encode");
            assert_eq!(re_enc, raw, "bit-exact re-encode mismatch on page {pn}");
        }
    }
}
