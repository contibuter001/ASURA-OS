//! GNOME keyring `sx-aes-1` secret exchange (gcr's GcrSecretExchange).
//! Byte-for-byte interoperable with gcr: DH over the 1536-bit IKE MODP group,
//! HKDF-SHA256 truncated to 16 bytes, AES-128-CBC with PKCS#7.

use std::fs::File;
use std::io::Read;

pub const SX_PROTOCOL: &str = "sx-aes-1";
pub const SX_PRIME_LEN: usize = 192;

const SX_PRIME_HEX: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1",
    "29024E088A67CC74020BBEA63B139B22514A08798E3404DD",
    "EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245",
    "E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D",
    "C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F",
    "83655D23DCA3AD961C62F356208552BB9ED529077096966D",
    "670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF",
);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BigUint {
    /// Little-endian 32-bit limbs, no trailing zeros.
    limbs: Vec<u32>,
}

impl BigUint {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn one() -> Self {
        Self { limbs: vec![1] }
    }

    fn from_u32(v: u32) -> Self {
        if v == 0 {
            Self::zero()
        } else {
            Self { limbs: vec![v] }
        }
    }

    fn from_bytes_be(bytes: &[u8]) -> Self {
        let mut limbs = Vec::new();
        let mut i = bytes.len();
        while i > 0 {
            let start = i.saturating_sub(4);
            let mut buf = [0u8; 4];
            buf[4 - (i - start)..].copy_from_slice(&bytes[start..i]);
            limbs.push(u32::from_be_bytes(buf));
            i = start;
        }
        let mut n = Self { limbs };
        n.normalize();
        n
    }

    fn from_hex(hex: &str) -> Self {
        let mut bytes = Vec::with_capacity(hex.len() / 2);
        let chars: Vec<u8> = hex.bytes().collect();
        let mut i = 0;
        if chars.len() % 2 == 1 {
            bytes.push(hex_val(chars[0]));
            i = 1;
        }
        while i < chars.len() {
            bytes.push((hex_val(chars[i]) << 4) | hex_val(chars[i + 1]));
            i += 2;
        }
        Self::from_bytes_be(&bytes)
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(last) => (self.limbs.len() - 1) * 32 + (32 - last.leading_zeros() as usize),
        }
    }

    fn to_bytes_be(&self) -> Vec<u8> {
        if self.is_zero() {
            return vec![0];
        }
        let mut out = Vec::with_capacity(self.limbs.len() * 4);
        for limb in self.limbs.iter().rev() {
            out.extend_from_slice(&limb.to_be_bytes());
        }
        while out.first() == Some(&0) {
            out.remove(0);
        }
        out
    }

    fn fill_bytes_be(&self, len: usize) -> Vec<u8> {
        let raw = self.to_bytes_be();
        if raw.len() >= len {
            return raw[raw.len() - len..].to_vec();
        }
        let mut out = vec![0u8; len];
        out[len - raw.len()..].copy_from_slice(&raw);
        out
    }

    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match self.limbs.len().cmp(&other.limbs.len()) {
            std::cmp::Ordering::Equal => {
                for i in (0..self.limbs.len()).rev() {
                    match self.limbs[i].cmp(&other.limbs[i]) {
                        std::cmp::Ordering::Equal => {}
                        o => return o,
                    }
                }
                std::cmp::Ordering::Equal
            }
            o => o,
        }
    }

    fn add(&self, other: &Self) -> Self {
        let n = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let a = *self.limbs.get(i).unwrap_or(&0) as u64;
            let b = *other.limbs.get(i).unwrap_or(&0) as u64;
            let s = a + b + carry;
            limbs.push(s as u32);
            carry = s >> 32;
        }
        if carry != 0 {
            limbs.push(carry as u32);
        }
        let mut out = Self { limbs };
        out.normalize();
        out
    }

    fn sub(&self, other: &Self) -> Self {
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0i64;
        for i in 0..self.limbs.len() {
            let a = self.limbs[i] as i64;
            let b = *other.limbs.get(i).unwrap_or(&0) as i64;
            let mut s = a - b - borrow;
            if s < 0 {
                s += 1 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            limbs.push(s as u32);
        }
        let mut out = Self { limbs };
        out.normalize();
        out
    }

    fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut limbs = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.limbs.iter().enumerate() {
                let idx = i + j;
                let cur = limbs[idx] as u64 + (a as u64) * (b as u64) + carry;
                limbs[idx] = cur as u32;
                carry = cur >> 32;
            }
            let mut k = i + other.limbs.len();
            while carry != 0 {
                let cur = limbs[k] as u64 + carry;
                limbs[k] = cur as u32;
                carry = cur >> 32;
                k += 1;
            }
        }
        let mut out = Self { limbs };
        out.normalize();
        out
    }

    fn shl_bits(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        let mut limbs = vec![0u32; limb_shift];
        if bit_shift == 0 {
            limbs.extend_from_slice(&self.limbs);
        } else {
            let mut carry = 0u32;
            for &limb in &self.limbs {
                limbs.push((limb << bit_shift) | carry);
                carry = limb >> (32 - bit_shift);
            }
            if carry != 0 {
                limbs.push(carry);
            }
        }
        let mut out = Self { limbs };
        out.normalize();
        out
    }

    fn bit(&self, i: usize) -> bool {
        let limb = i / 32;
        let off = i % 32;
        self.limbs.get(limb).map(|v| (v >> off) & 1 == 1).unwrap_or(false)
    }

    fn shr_bits(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let limb_shift = bits / 32;
        let bit_shift = bits % 32;
        if limb_shift >= self.limbs.len() {
            return Self::zero();
        }
        let mut limbs = Vec::with_capacity(self.limbs.len() - limb_shift);
        if bit_shift == 0 {
            limbs.extend_from_slice(&self.limbs[limb_shift..]);
        } else {
            for i in limb_shift..self.limbs.len() {
                let lo = self.limbs[i] >> bit_shift;
                let hi = self.limbs.get(i + 1).copied().unwrap_or(0) << (32 - bit_shift);
                limbs.push(lo | hi);
            }
        }
        let mut out = Self { limbs };
        out.normalize();
        out
    }

    fn rem(&self, modulus: &Self) -> Self {
        self.div_rem(modulus).1
    }

    fn div_rem_small(&self, d: u32) -> (Self, Self) {
        let mut q = vec![0u32; self.limbs.len()];
        let mut rem = 0u64;
        for i in (0..self.limbs.len()).rev() {
            let cur = (rem << 32) | u64::from(self.limbs[i]);
            q[i] = (cur / u64::from(d)) as u32;
            rem = cur % u64::from(d);
        }
        let mut quot = Self { limbs: q };
        quot.normalize();
        (quot, Self::from_u32(rem as u32))
    }

    fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        if divisor.is_zero() {
            return (Self::zero(), Self::zero());
        }
        if self.cmp(divisor) == std::cmp::Ordering::Less {
            return (Self::zero(), self.clone());
        }
        if divisor.limbs.len() == 1 {
            return self.div_rem_small(divisor.limbs[0]);
        }
        let n = divisor.limbs.len();
        let shift = divisor.limbs[n - 1].leading_zeros() as usize;
        let v = divisor.shl_bits(shift);
        let mut u = self.shl_bits(shift);
        let m = u.limbs.len().saturating_sub(n);
        while u.limbs.len() < m + n + 1 {
            u.limbs.push(0);
        }
        let vn1 = u64::from(v.limbs[n - 1]);
        let vn2 = u64::from(v.limbs[n - 2]);
        let mut q_limbs = vec![0u32; m + 1];
        for j in (0..=m).rev() {
            let uj_n = u64::from(*u.limbs.get(j + n).unwrap_or(&0));
            let uj_n1 = u64::from(u.limbs[j + n - 1]);
            let uj_n2 = u64::from(*u.limbs.get(j + n - 2).unwrap_or(&0));
            let numer = (uj_n << 32) | uj_n1;
            let mut qhat = if uj_n == vn1 {
                0xffff_ffff
            } else {
                numer / vn1
            };
            let mut rhat = numer - qhat * vn1;
            while rhat < (1u64 << 32) && qhat * vn2 > ((rhat << 32) | uj_n2) {
                qhat -= 1;
                rhat += vn1;
            }
            let mut carry = 0u64;
            let mut borrow = 0i64;
            for i in 0..n {
                let p = qhat * u64::from(v.limbs[i]) + carry;
                carry = p >> 32;
                let t = i64::from(u.limbs[j + i]) - i64::from(p as u32) - borrow;
                if t < 0 {
                    u.limbs[j + i] = (t + (1i64 << 32)) as u32;
                    borrow = 1;
                } else {
                    u.limbs[j + i] = t as u32;
                    borrow = 0;
                }
            }
            let top = i64::from(*u.limbs.get(j + n).unwrap_or(&0)) - carry as i64 - borrow;
            if top < 0 {
                qhat -= 1;
                let mut c = 0u64;
                for i in 0..n {
                    let s = u64::from(u.limbs[j + i]) + u64::from(v.limbs[i]) + c;
                    u.limbs[j + i] = s as u32;
                    c = s >> 32;
                }
                if j + n < u.limbs.len() {
                    let s = u64::from(u.limbs[j + n]) + c;
                    u.limbs[j + n] = s as u32;
                }
            } else if j + n < u.limbs.len() {
                u.limbs[j + n] = top as u32;
            }
            q_limbs[j] = qhat as u32;
        }
        u.limbs.truncate(n);
        let mut rem = Self { limbs: u.limbs }.shr_bits(shift);
        rem.normalize();
        let mut quot = Self { limbs: q_limbs };
        quot.normalize();
        (quot, rem)
    }

    fn modpow(&self, exp: &Self, modulus: &Self) -> Self {
        if modulus == &Self::one() {
            return Self::zero();
        }
        let mut result = Self::one();
        let mut base = self.rem(modulus);
        let bits = exp.bit_len();
        for i in 0..bits {
            if exp.bit(i) {
                result = result.mul(&base).rem(modulus);
            }
            base = base.mul(&base).rem(modulus);
        }
        result
    }
}

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

fn sx_prime() -> BigUint {
    BigUint::from_hex(SX_PRIME_HEX)
}

fn urandom(n: usize) -> Result<Vec<u8>, String> {
    let mut f = File::open("/dev/urandom").map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

pub struct SecretExchange {
    priv_key: Option<BigUint>,
    pub_key: Option<BigUint>,
    key: Vec<u8>,
    derived: bool,
}

impl SecretExchange {
    pub fn new() -> Self {
        Self {
            priv_key: None,
            pub_key: None,
            key: Vec::new(),
            derived: false,
        }
    }

    pub fn generate(&mut self) -> Result<(), String> {
        if self.priv_key.is_some() {
            return Ok(());
        }
        let prime = sx_prime();
        let max = prime.sub(&BigUint::from_u32(2)); // [0, p-3)
        loop {
            let bytes = urandom(SX_PRIME_LEN)?;
            let mut k = BigUint::from_bytes_be(&bytes);
            if k.cmp(&max) != std::cmp::Ordering::Less {
                k = k.rem(&max);
            }
            k = k.add(&BigUint::one()); // [1, p-2]
            if k.is_zero() {
                continue;
            }
            self.pub_key = Some(BigUint::from_u32(2).modpow(&k, &prime));
            self.priv_key = Some(k);
            return Ok(());
        }
    }

    pub fn begin(&mut self) -> Result<String, String> {
        self.generate()?;
        let pub_bytes = self.pub_key.as_ref().unwrap().to_bytes_be();
        Ok(encode_key_file(&[("public", &b64(&pub_bytes))]))
    }

    pub fn receive(&mut self, s: &str) -> Result<Option<Vec<u8>>, String> {
        let fields = parse_key_file(s);
        self.generate()?;
        if !self.derived {
            let peer_b64 = fields
                .iter()
                .find(|(k, _)| k == "public")
                .map(|(_, v)| v.as_str())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| "secret exchange: missing public key".to_string())?;
            let peer_bytes = b64_decode(peer_b64)?;
            let peer = BigUint::from_bytes_be(&peer_bytes);
            let prime = sx_prime();
            let shared = peer.modpow(self.priv_key.as_ref().unwrap(), &prime);
            let ikm = shared.fill_bytes_be(SX_PRIME_LEN);
            self.key = hkdf_sha256(&ikm, None, None, 16);
            self.derived = true;
        }
        let Some(sec_b64) = fields.iter().find(|(k, _)| k == "secret").map(|(_, v)| v.clone()) else {
            return Ok(None);
        };
        let iv_b64 = fields
            .iter()
            .find(|(k, _)| k == "iv")
            .map(|(_, v)| v.as_str())
            .unwrap_or("");
        let iv = b64_decode(iv_b64)?;
        let ct = b64_decode(&sec_b64)?;
        Ok(Some(self.decrypt(&ct, &iv)?))
    }

    pub fn send(&mut self, secret: Option<&[u8]>) -> Result<String, String> {
        if !self.derived {
            return Err("secret exchange: key not yet derived".into());
        }
        let pub_bytes = self.pub_key.as_ref().unwrap().to_bytes_be();
        let pub_b64 = b64(&pub_bytes);
        if let Some(secret) = secret {
            let (ct, iv) = self.encrypt(secret)?;
            let ct_b64 = b64(&ct);
            let iv_b64 = b64(&iv);
            Ok(encode_key_file(&[
                ("public", &pub_b64),
                ("secret", &ct_b64),
                ("iv", &iv_b64),
            ]))
        } else {
            Ok(encode_key_file(&[("public", &pub_b64)]))
        }
    }

    pub fn derived_key(&self) -> &[u8] {
        &self.key
    }

    fn encrypt(&self, plain: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
        let iv = urandom(16)?;
        let padded = pkcs7_pad(plain, 16);
        let ct = aes128_cbc_encrypt(&self.key, &iv, &padded)?;
        Ok((ct, iv))
    }

    fn decrypt(&self, ct: &[u8], iv: &[u8]) -> Result<Vec<u8>, String> {
        if iv.len() != 16 {
            return Err("secret exchange: bad iv length".into());
        }
        if ct.is_empty() || ct.len() % 16 != 0 {
            return Err("secret exchange: bad ciphertext length".into());
        }
        let pt = aes128_cbc_decrypt(&self.key, iv, ct)?;
        pkcs7_unpad(&pt, 16)
    }
}

pub fn hkdf_sha256(ikm: &[u8], salt: Option<&[u8]>, info: Option<&[u8]>, length: usize) -> Vec<u8> {
    let zero_salt = [0u8; 32];
    let salt = salt.unwrap_or(&zero_salt);
    let info = info.unwrap_or(&[]);
    let prk = hmac_sha256(salt, ikm);
    let mut out = Vec::with_capacity(length);
    let mut prev = Vec::new();
    let mut i = 1u8;
    while out.len() < length {
        let mut block = Vec::new();
        block.extend_from_slice(&prev);
        block.extend_from_slice(info);
        block.push(i);
        prev = hmac_sha256(&prk, &block);
        out.extend_from_slice(&prev);
        i = i.wrapping_add(1);
    }
    out.truncate(length);
    out
}

pub fn pkcs7_pad(data: &[u8], block: usize) -> Vec<u8> {
    let n = block - (data.len() % block);
    let mut out = data.to_vec();
    out.extend(std::iter::repeat(n as u8).take(n));
    out
}

pub fn pkcs7_unpad(data: &[u8], block: usize) -> Result<Vec<u8>, String> {
    let n = data.len();
    if n == 0 || n % block != 0 {
        return Err("secret exchange: bad padding".into());
    }
    let pad = data[n - 1] as usize;
    if pad == 0 || pad > block || pad > n {
        return Err("secret exchange: bad padding".into());
    }
    if data[n - pad..].iter().any(|&b| b as usize != pad) {
        return Err("secret exchange: bad padding".into());
    }
    Ok(data[..n - pad].to_vec())
}

fn encode_key_file(entries: &[(&str, &str)]) -> String {
    let mut b = format!("[{SX_PROTOCOL}]\n");
    for (k, v) in entries {
        b.push_str(k);
        b.push('=');
        b.push_str(v);
        b.push('\n');
    }
    b
}

fn parse_key_file(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in s.split('\n') {
        let line = line.trim();
        if line.is_empty() || line.starts_with('[') || line.starts_with('#') {
            continue;
        }
        if let Some(i) = line.find('=') {
            if i > 0 {
                out.push((
                    line[..i].trim().to_string(),
                    line[i + 1..].trim().to_string(),
                ));
            }
        }
    }
    out
}

fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };
        out.push(T[(b0 >> 2) as usize] as char);
        out.push(T[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < data.len() {
            out.push(T[(((b1 & 15) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < data.len() {
            out.push(T[(b2 & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if bytes.len() % 4 != 0 {
        return Err("invalid base64".into());
    }
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let a = val(chunk[0]).ok_or("invalid base64")?;
        let b = val(chunk[1]).ok_or("invalid base64")?;
        let c = if chunk[2] == b'=' {
            0
        } else {
            val(chunk[2]).ok_or("invalid base64")?
        };
        let d = if chunk[3] == b'=' {
            0
        } else {
            val(chunk[3]).ok_or("invalid base64")?
        };
        out.push((a << 2) | (b >> 4));
        if pad < 2 {
            out.push((b << 4) | (c >> 2));
        }
        if pad < 1 {
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > 64 {
        sha256(key)
    } else {
        key.to_vec()
    };
    k.resize(64, 0);
    let mut ipad = vec![0x36u8; 64];
    let mut opad = vec![0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = ipad;
    inner.extend_from_slice(data);
    let inner_hash = sha256(&inner);
    let mut outer = opad;
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

fn sha256(data: &[u8]) -> Vec<u8> {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = Vec::with_capacity(32);
    for v in h {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const AES_INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

fn xtime(x: u8) -> u8 {
    let mut v = (x as u16) << 1;
    if v & 0x100 != 0 {
        v ^= 0x11b;
    }
    v as u8
}

fn aes_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

fn aes128_expand(key: &[u8]) -> Result<[u8; 176], String> {
    if key.len() != 16 {
        return Err("secret exchange: bad aes key".into());
    }
    let mut rk = [0u8; 176];
    rk[..16].copy_from_slice(key);
    let rcon = [0x01u8, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];
    let mut i = 16;
    let mut r = 0;
    while i < 176 {
        let mut t = [rk[i - 4], rk[i - 3], rk[i - 2], rk[i - 1]];
        if i % 16 == 0 {
            t = [
                AES_SBOX[t[1] as usize] ^ rcon[r],
                AES_SBOX[t[2] as usize],
                AES_SBOX[t[3] as usize],
                AES_SBOX[t[0] as usize],
            ];
            r += 1;
        }
        for j in 0..4 {
            rk[i + j] = rk[i + j - 16] ^ t[j];
        }
        i += 4;
    }
    Ok(rk)
}

fn add_round_key(state: &mut [u8; 16], rk: &[u8], round: usize) {
    for i in 0..16 {
        state[i] ^= rk[round * 16 + i];
    }
}

fn sub_bytes(state: &mut [u8; 16]) {
    for b in state.iter_mut() {
        *b = AES_SBOX[*b as usize];
    }
}

fn inv_sub_bytes(state: &mut [u8; 16]) {
    for b in state.iter_mut() {
        *b = AES_INV_SBOX[*b as usize];
    }
}

fn shift_rows(state: &mut [u8; 16]) {
    let s = *state;
    state[1] = s[5];
    state[5] = s[9];
    state[9] = s[13];
    state[13] = s[1];
    state[2] = s[10];
    state[6] = s[14];
    state[10] = s[2];
    state[14] = s[6];
    state[3] = s[15];
    state[7] = s[3];
    state[11] = s[7];
    state[15] = s[11];
}

fn inv_shift_rows(state: &mut [u8; 16]) {
    let s = *state;
    state[1] = s[13];
    state[5] = s[1];
    state[9] = s[5];
    state[13] = s[9];
    state[2] = s[10];
    state[6] = s[14];
    state[10] = s[2];
    state[14] = s[6];
    state[3] = s[7];
    state[7] = s[11];
    state[11] = s[15];
    state[15] = s[3];
}

fn mix_columns(state: &mut [u8; 16]) {
    for c in 0..4 {
        let i = c * 4;
        let a = [state[i], state[i + 1], state[i + 2], state[i + 3]];
        state[i] = xtime(a[0]) ^ xtime(a[1]) ^ a[1] ^ a[2] ^ a[3];
        state[i + 1] = a[0] ^ xtime(a[1]) ^ xtime(a[2]) ^ a[2] ^ a[3];
        state[i + 2] = a[0] ^ a[1] ^ xtime(a[2]) ^ xtime(a[3]) ^ a[3];
        state[i + 3] = xtime(a[0]) ^ a[0] ^ a[1] ^ a[2] ^ xtime(a[3]);
    }
}

fn inv_mix_columns(state: &mut [u8; 16]) {
    for c in 0..4 {
        let i = c * 4;
        let a = [state[i], state[i + 1], state[i + 2], state[i + 3]];
        state[i] = aes_mul(a[0], 0x0e) ^ aes_mul(a[1], 0x0b) ^ aes_mul(a[2], 0x0d) ^ aes_mul(a[3], 0x09);
        state[i + 1] =
            aes_mul(a[0], 0x09) ^ aes_mul(a[1], 0x0e) ^ aes_mul(a[2], 0x0b) ^ aes_mul(a[3], 0x0d);
        state[i + 2] =
            aes_mul(a[0], 0x0d) ^ aes_mul(a[1], 0x09) ^ aes_mul(a[2], 0x0e) ^ aes_mul(a[3], 0x0b);
        state[i + 3] =
            aes_mul(a[0], 0x0b) ^ aes_mul(a[1], 0x0d) ^ aes_mul(a[2], 0x09) ^ aes_mul(a[3], 0x0e);
    }
}

fn aes128_encrypt_block(rk: &[u8; 176], block: &mut [u8; 16]) {
    add_round_key(block, rk, 0);
    for round in 1..10 {
        sub_bytes(block);
        shift_rows(block);
        mix_columns(block);
        add_round_key(block, rk, round);
    }
    sub_bytes(block);
    shift_rows(block);
    add_round_key(block, rk, 10);
}

fn aes128_decrypt_block(rk: &[u8; 176], block: &mut [u8; 16]) {
    add_round_key(block, rk, 10);
    for round in (1..10).rev() {
        inv_shift_rows(block);
        inv_sub_bytes(block);
        add_round_key(block, rk, round);
        inv_mix_columns(block);
    }
    inv_shift_rows(block);
    inv_sub_bytes(block);
    add_round_key(block, rk, 0);
}

fn aes128_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let rk = aes128_expand(key)?;
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    let mut out = vec![0u8; data.len()];
    for (i, chunk) in data.chunks(16).enumerate() {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        for j in 0..16 {
            block[j] ^= prev[j];
        }
        aes128_encrypt_block(&rk, &mut block);
        out[i * 16..i * 16 + 16].copy_from_slice(&block);
        prev = block;
    }
    Ok(out)
}

fn aes128_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let rk = aes128_expand(key)?;
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    let mut out = vec![0u8; data.len()];
    for (i, chunk) in data.chunks(16).enumerate() {
        let mut block = [0u8; 16];
        block.copy_from_slice(chunk);
        let cipher = block;
        aes128_decrypt_block(&rk, &mut block);
        for j in 0..16 {
            block[j] ^= prev[j];
        }
        out[i * 16..i * 16 + 16].copy_from_slice(&block);
        prev = cipher;
    }
    Ok(out)
}

pub fn prime_bit_len() -> usize {
    sx_prime().bit_len()
}

pub fn prime_byte_len() -> usize {
    sx_prime().to_bytes_be().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_exchange_prime() {
        assert_eq!(prime_bit_len(), 1536);
        assert_eq!(prime_byte_len(), SX_PRIME_LEN);
    }

    #[test]
    fn secret_exchange_round_trip() {
        let secrets: Vec<Vec<u8>> = vec![
            b"hunter2".to_vec(),
            b"".to_vec(),
            b"a".to_vec(),
            vec![b'x'; 16],
            "pâsswörd with spaces 🔐".as_bytes().to_vec(),
        ];
        for secret in secrets {
            let mut prompter = SecretExchange::new();
            let begin = prompter.begin().expect("begin");
            let mut client = SecretExchange::new();
            client.receive(&begin).expect("client receive");
            let client_pub = client.send(None).expect("client send");
            prompter.receive(&client_pub).expect("prompter receive");
            assert_eq!(prompter.derived_key(), client.derived_key());
            let sealed = prompter.send(Some(&secret)).expect("prompter send");
            let got = client.receive(&sealed).expect("client decrypt").unwrap();
            assert_eq!(got, secret);
        }
    }

    #[test]
    fn hkdf_vector() {
        let ikm = vec![0x0bu8; 22];
        let salt = hex_decode("000102030405060708090a0b0c");
        let info = hex_decode("f0f1f2f3f4f5f6f7f8f9");
        let want = hex_decode(
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865",
        );
        let got = hkdf_sha256(&ikm, Some(&salt), Some(&info), 42);
        assert_eq!(got, want);
    }

    #[test]
    fn pkcs7_round_trip() {
        let inputs: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"a".to_vec(),
            vec![b'z'; 15],
            vec![b'z'; 16],
        ];
        for input in inputs {
            let padded = pkcs7_pad(&input, 16);
            assert_eq!(padded.len() % 16, 0);
            assert!(!padded.is_empty());
            assert!(padded.len() > input.len());
            let out = pkcs7_unpad(&padded, 16).unwrap();
            assert_eq!(out, input);
        }
        assert!(pkcs7_unpad(&[1, 2, 3], 16).is_err());
    }

    fn hex_decode(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }
}
