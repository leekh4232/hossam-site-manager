//! 인증서 파일 검사(만료일, 키 짝, CA 서명). hsm/tls.py 대응.
//!
//! Python 판은 표준 ssl 모듈로 실제 TLS 연결을 만들어 확인함. 여기서는 PEM·DER 를 직접 읽고,
//! CA 서명 확인과 Ed25519 공개 키 계산만 RustCrypto(rsa, p256, p384, ed25519-dalek)에 맡김. 오류 문구는 Python 판과 같음.

use std::path::Path;


use crate::util::{HsmError, Result, now_secs, sha256_hex};

pub(crate) fn need(what: &str, path: &str) -> Result<()> {
    if !Path::new(path).is_file() {
        crate::bail!("{what} 파일이 없음: {path}");
    }
    Ok(())
}

// ---- PEM

/// (이름, 머리글 줄들, 내용) 목록. 예: ("CERTIFICATE", [], DER)
pub(crate) fn pem_blocks(text: &str) -> Vec<(String, Vec<String>, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(label) = line.trim().strip_prefix("-----BEGIN ").and_then(|l| l.strip_suffix("-----")) else { continue };
        let (mut headers, mut b64) = (Vec::new(), String::new());
        for l in lines.by_ref() {
            let l = l.trim();
            if l.starts_with("-----END ") {
                break;
            }
            if l.contains(':') {
                headers.push(l.to_string());
            } else {
                b64.push_str(l);
            }
        }
        out.push((label.to_string(), headers, base64(&b64)));
    }
    out
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

// ---- DER

/// DER 값 하나: 꼬리표, 내용, 꼬리표부터 끝까지의 원래 바이트
#[derive(Clone, Copy)]
pub(crate) struct Tlv<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    pub raw: &'a [u8],
}

/// 맨 앞의 값 하나와 나머지
pub(crate) fn tlv(data: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *data.first()?;
    let first = *data.get(1)? as usize;
    let (len, head) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *data.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let end = head.checked_add(len)?;
    if data.len() < end {
        return None;
    }
    Some((Tlv { tag, body: &data[head..end], raw: &data[..end] }, &data[end..]))
}

/// SEQUENCE 안의 값들
pub(crate) fn items(body: &[u8]) -> Option<Vec<Tlv<'_>>> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (t, r) = tlv(rest)?;
        out.push(t);
        rest = r;
    }
    Some(out)
}

/// INTEGER 의 앞쪽 0 을 뺀 값(비교용)
pub(crate) fn int_bytes(b: &[u8]) -> &[u8] {
    let mut b = b;
    while b.len() > 1 && b[0] == 0 {
        b = &b[1..];
    }
    b
}

/// BIT STRING 의 내용(앞의 남는 비트 수 한 바이트를 뺌)
pub(crate) fn bits(t: Tlv<'_>) -> Option<&[u8]> {
    (t.tag == 0x03 && !t.body.is_empty()).then(|| &t.body[1..])
}

pub(crate) const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
pub(crate) const OID_EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_ED25519: &[u8] = &[0x2b, 0x65, 0x70];
pub(crate) const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
pub(crate) const OID_P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
pub(crate) const OID_BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
pub(crate) const OID_SUBJECT_ALT_NAME: &[u8] = &[0x55, 0x1d, 0x11];

pub(crate) const SHA256_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b];
const SHA384_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
const SHA512_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
const SHA1_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x05];
pub(crate) const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
pub(crate) const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];

/// 인증서에서 쓰는 부분
pub(crate) struct Cert<'a> {
    tbs: &'a [u8],
    version: i64,
    issuer: &'a [u8],
    pub subject: &'a [u8],
    pub not_after: f64,
    pub spki: Tlv<'a>,
    sig_alg: &'a [u8],
    signature: &'a [u8],
    pub is_ca: bool,
}

/// UTCTime(YYMMDDHHMMSSZ)·GeneralizedTime(YYYYMMDDHHMMSSZ) → 1970년부터 초
fn der_time(t: Tlv) -> Option<f64> {
    let s = std::str::from_utf8(t.body).ok()?.strip_suffix('Z')?;
    let (y, rest) = match t.tag {
        0x17 => {
            let yy: i64 = s.get(..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, s.get(2..)?)
        }
        0x18 => (s.get(..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    let n = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let (mo, d, h, mi, se) = (n(0)?, n(2)?, n(4)?, n(6)?, n(8)?);
    // 연·월·일 → 날 수(Howard Hinnant 의 days_from_civil)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86400 + h * 3600 + mi * 60 + se) as f64)
}

pub(crate) fn parse_cert(der: &[u8]) -> Option<Cert<'_>> {
    let (outer, _) = tlv(der)?;
    let top = items(outer.body)?;
    let (tbs, alg, sig) = (top.first()?, top.get(1)?, top.get(2)?);
    let fields = items(tbs.body)?;
    let mut i = 0;
    let mut version = 1;
    if fields.first()?.tag == 0xa0 {
        version = 1 + items(fields[0].body)?.first()?.body.last().copied().unwrap_or(0) as i64;
        i = 1;
    }
    // serial, signature, issuer, validity, subject, spki
    let issuer = fields.get(i + 2)?.raw;
    let validity = items(fields.get(i + 3)?.body)?;
    let subject = fields.get(i + 4)?.raw;
    let spki = *fields.get(i + 5)?;
    let mut is_ca = false;
    for f in &fields[i + 6..] {
        if f.tag != 0xa3 {
            continue;
        }
        for ext in items(items(f.body)?.first()?.body)? {
            let parts = items(ext.body)?;
            if parts.first()?.body != OID_BASIC_CONSTRAINTS {
                continue;
            }
            let value = parts.last()?.body;
            let (bc, _) = tlv(value)?;
            is_ca = items(bc.body)?.first().is_some_and(|b| b.tag == 0x01 && b.body.first().is_some_and(|v| *v != 0));
        }
    }
    // 확장이 없는 옛 v1 자체 서명 인증서는 OpenSSL 도 CA 로 봄
    if version == 1 && issuer == subject {
        is_ca = true;
    }
    Some(Cert {
        tbs: tbs.raw,
        version,
        issuer,
        subject,
        not_after: der_time(*validity.get(1)?)?,
        spki,
        sig_alg: items(alg.body)?.first()?.body,
        signature: bits(*sig)?,
        is_ca,
    })
}

/// (알고리즘 OID, 곡선 OID 또는 빈 것, 공개 키 바이트)
pub(crate) fn spki_parts(spki: Tlv<'_>) -> Option<(&[u8], &[u8], &[u8])> {
    let parts = items(spki.body)?;
    let alg = items(parts.first()?.body)?;
    let curve = alg.get(1).filter(|p| p.tag == 0x06).map(|p| p.body).unwrap_or(&[]);
    Some((alg.first()?.body, curve, bits(*parts.get(1)?)?))
}

/// issuer 의 공개 키로 cert 의 서명을 확인함
pub(crate) fn signed_by(cert: &Cert, issuer: &Cert) -> bool {
    cert.issuer == issuer.subject && verify(issuer.spki, cert.sig_alg, cert.tbs, cert.signature)
}

/// 공개 키로 msg 의 서명을 확인함
pub(crate) fn verify(spki: Tlv, sig_alg: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    let Some((_, curve, key)) = spki_parts(spki) else { return false };
    match sig_alg {
        SHA256_RSA => rsa_verify::<sha2::Sha256>(key, msg, sig),
        SHA384_RSA => rsa_verify::<sha2::Sha384>(key, msg, sig),
        SHA512_RSA => rsa_verify::<sha2::Sha512>(key, msg, sig),
        SHA1_RSA => rsa_verify::<sha1::Sha1>(key, msg, sig),
        ECDSA_SHA256 => ec_verify(curve, key, &hash::<sha2::Sha256>(msg), sig),
        ECDSA_SHA384 => ec_verify(curve, key, &hash::<sha2::Sha384>(msg), sig),
        OID_ED25519 => (|| {
            use ed25519_dalek::Verifier;
            let k = ed25519_dalek::VerifyingKey::from_bytes(key.try_into().ok()?).ok()?;
            k.verify(msg, &ed25519_dalek::Signature::from_slice(sig).ok()?).ok()
        })()
        .is_some(),
        _ => false, // RSA-PSS 등은 확인하지 못해 서명되지 않은 것으로 봄
    }
}

pub(crate) fn hash<D: sha2::Digest>(msg: &[u8]) -> Vec<u8> {
    D::digest(msg).to_vec()
}

/// RSA PKCS#1 v1.5. 키는 SubjectPublicKeyInfo 안의 RSAPublicKey(n, e)
fn rsa_verify<D: sha2::Digest + sha2::digest::const_oid::AssociatedOid>(public: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    use rsa::BoxedUint;
    (|| {
        let (seq, _) = tlv(public)?;
        let v = items(seq.body)?;
        let (n, e) = (int_bytes(v.first()?.body), int_bytes(v.get(1)?.body));
        let n = BoxedUint::from_be_slice(n, (n.len() * 8) as u32).ok()?;
        let e = BoxedUint::from_be_slice(e, (e.len().max(1) * 8) as u32).ok()?;
        use rsa::signature::Verifier;
        let key = rsa::pkcs1v15::VerifyingKey::<D>::new(rsa::PublicKey::new_with_size_limits(n, e, 1024..=8192).ok()?);
        key.verify(msg, &rsa::pkcs1v15::Signature::try_from(sig).ok()?).ok()
    })()
    .is_some()
}

/// ECDSA. 해시는 부르는 쪽이 서명 방식대로 냄(P-256 에 SHA-384 같은 조합도 있음)
fn ec_verify(curve: &[u8], public: &[u8], prehash: &[u8], sig: &[u8]) -> bool {
    use p256::ecdsa::signature::hazmat::PrehashVerifier;
    if curve == OID_P256 {
        let (Ok(k), Ok(s)) = (p256::ecdsa::VerifyingKey::from_sec1_bytes(public), p256::ecdsa::Signature::from_der(sig)) else { return false };
        k.verify_prehash(prehash, &s).is_ok()
    } else if curve == OID_P384 {
        let (Ok(k), Ok(s)) = (p384::ecdsa::VerifyingKey::from_sec1_bytes(public), p384::ecdsa::Signature::from_der(sig)) else { return false };
        k.verify_prehash(prehash, &s).is_ok()
    } else {
        false
    }
}

// ---- 개인 키

enum KeyRead {
    /// 비교할 공개 키. RSA 는 (n, e), 나머지는 공개 키 바이트
    Rsa(Vec<u8>, Vec<u8>),
    Raw(Vec<u8>),
    /// 읽었지만 파일에 공개 키가 없어 짝을 비교하지 못함(공개 키가 빠진 EC 키)
    Unknown,
}

fn rsa_public(rsa_private: &[u8]) -> Option<KeyRead> {
    let (seq, _) = tlv(rsa_private)?;
    let v = items(seq.body)?;
    Some(KeyRead::Rsa(int_bytes(v.get(1)?.body).to_vec(), int_bytes(v.get(2)?.body).to_vec()))
}

fn ec_public(sec1: &[u8]) -> Option<KeyRead> {
    let (seq, _) = tlv(sec1)?;
    let v = items(seq.body)?;
    v.first()?;
    for f in &v[2..] {
        if f.tag == 0xa1 {
            return Some(KeyRead::Raw(bits(tlv(f.body)?.0)?.to_vec()));
        }
    }
    Some(KeyRead::Unknown)
}

fn read_key(text: &str) -> Option<KeyRead> {
    for (label, headers, der) in pem_blocks(text) {
        if headers.iter().any(|h| h.contains("ENCRYPTED")) {
            return None;
        }
        let der = der?;
        match label.as_str() {
            "RSA PRIVATE KEY" => return rsa_public(&der),
            "EC PRIVATE KEY" => return ec_public(&der),
            "PRIVATE KEY" => {
                let (seq, _) = tlv(&der)?;
                let v = items(seq.body)?;
                let oid = items(v.get(1)?.body)?.first()?.body;
                let inner = v.get(2)?.body;
                return match oid {
                    OID_RSA => rsa_public(inner),
                    OID_EC => ec_public(inner),
                    // privateKey 는 OCTET STRING 안의 32바이트 씨앗
                    OID_ED25519 => {
                        let seed: [u8; 32] = tlv(inner)?.0.body.try_into().ok()?;
                        Some(KeyRead::Raw(ed25519_dalek::SigningKey::from_bytes(&seed).verifying_key().to_bytes().to_vec()))
                    }
                    _ => None,
                };
            }
            _ => {}
        }
    }
    None
}

fn matches(key: &KeyRead, spki: Tlv) -> bool {
    let Some((alg, _, public)) = spki_parts(spki) else { return false };
    match key {
        KeyRead::Unknown => true,
        KeyRead::Raw(k) => alg != OID_RSA && k == public,
        KeyRead::Rsa(n, e) => {
            let Some((seq, _)) = tlv(public) else { return false };
            let Some(v) = items(seq.body) else { return false };
            alg == OID_RSA && v.len() == 2 && int_bytes(v[0].body) == n.as_slice() && int_bytes(v[1].body) == e.as_slice()
        }
    }
}

pub(crate) fn first_cert(text: &str) -> Option<Vec<u8>> {
    pem_blocks(text).into_iter().find(|(l, _, _)| l == "CERTIFICATE").and_then(|(_, _, d)| d)
}

/// 확장의 값(OCTET STRING 의 내용)
pub(crate) fn extension<'a>(cert: &Cert<'a>, oid: &[u8]) -> Option<&'a [u8]> {
    let fields = items(tlv(cert.tbs)?.0.body)?;
    let all = items(items(fields.iter().find(|f| f.tag == 0xa3)?.body)?.first()?.body)?;
    all.into_iter().find_map(|e| {
        let parts = items(e.body)?;
        (parts.first()?.body == oid).then(|| parts.last().map(|v| v.body))?
    })
}

/// 인증서가 맞는 이름과 IP(SAN)
pub(crate) fn hosts(cert: &Cert) -> Vec<String> {
    let names = extension(cert, OID_SUBJECT_ALT_NAME).and_then(|v| items(tlv(v)?.0.body)).unwrap_or_default();
    names
        .iter()
        .filter_map(|n| match n.tag {
            0x82 => Some(String::from_utf8_lossy(n.body).into_owned()),
            0x87 => <[u8; 4]>::try_from(n.body)
                .map(|b| std::net::IpAddr::from(b).to_string())
                .or_else(|_| <[u8; 16]>::try_from(n.body).map(|b| std::net::IpAddr::from(b).to_string()))
                .ok(),
            _ => None,
        })
        .collect()
}

/// 인증서 파일의 첫 인증서(DER)
pub(crate) fn load_cert(path: &str) -> Result<Vec<u8>> {
    need("인증서", path)?;
    first_cert(&String::from_utf8_lossy(&std::fs::read(path)?))
        .filter(|der| parse_cert(der).is_some())
        .ok_or_else(|| HsmError(format!("인증서를 읽지 못함(PEM 형식이어야 함): {path}")))
}

/// 만료까지 남은 날. 쓸 수 없으면 HsmError
pub fn check_tls(cert: &str, key: &str) -> Result<i64> {
    need("인증서", cert)?;
    need("키", key)?;
    let cert_text = std::fs::read(cert).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let der = first_cert(&cert_text);
    let Some(parsed) = der.as_deref().and_then(parse_cert) else {
        crate::bail!("인증서를 읽지 못함(PEM 형식이어야 함): {cert}");
    };
    let key_text = std::fs::read(key).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    // 암호가 걸린 키는 묻지 않고 실패함
    let Some(k) = read_key(&key_text) else {
        crate::bail!("키를 읽지 못함(암호 없는 PEM 이어야 함): {key}");
    };
    if !matches(&k, parsed.spki) {
        crate::bail!("키가 인증서와 짝이 맞지 않음");
    }
    let left = parsed.not_after - now_secs();
    if left <= 0.0 {
        crate::bail!("인증서가 만료됨: {cert}");
    }
    Ok((left / 86400.0).floor() as i64)
}

/// -----BEGIN CERTIFICATE-----\r?\n(?:[A-Za-z0-9+/=]{1,76}\r?\n)+-----END CERTIFICATE-----\s* 와 같은지
fn one_cert(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("-----BEGIN CERTIFICATE-----") else { return false };
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n'));
    let Some(mut rest) = rest else { return false };
    let mut lines = 0;
    loop {
        if let Some(tail) = rest.strip_prefix("-----END CERTIFICATE-----") {
            return lines > 0 && tail.chars().all(char::is_whitespace);
        }
        let Some(eol) = rest.find('\n') else { return false };
        let line = rest[..eol].strip_suffix('\r').unwrap_or(&rest[..eol]);
        if line.is_empty() || line.len() > 76 || !line.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=')) {
            return false;
        }
        lines += 1;
        rest = &rest[eol + 1..];
    }
}

/// 휴대폰에 넘길 공개 CA 의 (내용, SHA-256 지문). 바깥에 그대로 내보내므로 인증서 하나만 든 파일만 받음
pub fn read_ca(ca: &str, cert: &str, key: &str) -> Result<(String, String)> {
    let _ = key; // Python 판은 키까지 실어 연결해 봄. 키는 check_tls 가 이미 확인함
    need("CA 인증서", ca)?;
    let text = String::from_utf8_lossy(&std::fs::read(ca)?).into_owned();
    if !one_cert(&text) {
        crate::bail!("CA 파일에는 인증서 하나만 있어야 함: {ca}");
    }
    let ca_der = first_cert(&text).ok_or_else(|| HsmError(format!("CA 인증서를 읽지 못함: {ca}")))?;
    let Some(ca_cert) = parse_cert(&ca_der) else {
        crate::bail!("CA 인증서를 읽지 못함: {ca}");
    };
    if !ca_cert.is_ca {
        crate::bail!("CA 인증서가 아님: {ca}");
    }
    // 사이트 인증서 파일에 중간 인증서가 함께 있으면 그것을 거쳐 이 CA 까지 이어지는지 봄(TLS 연결 때와 같음)
    let site_text = String::from_utf8_lossy(&std::fs::read(cert)?).into_owned();
    let chain: Vec<Vec<u8>> = pem_blocks(&site_text).into_iter().filter(|(l, _, _)| l == "CERTIFICATE").filter_map(|(_, _, d)| d).collect();
    let parsed: Vec<Cert> = chain.iter().filter_map(|d| parse_cert(d)).collect();
    let now = now_secs();
    let mut ok = false;
    if let Some(mut current) = parsed.first() {
        for _ in 0..=parsed.len() {
            if signed_by(current, &ca_cert) {
                ok = ca_cert.not_after > now;
                break;
            }
            match parsed.iter().find(|c| c.version > 0 && signed_by(current, c) && !std::ptr::eq(*c, current)) {
                Some(next) => current = next,
                None => break,
            }
        }
    }
    if !ok {
        crate::bail!("사이트 인증서가 이 CA 로 서명되지 않음");
    }
    let hex = sha256_hex(&ca_der).to_uppercase();
    let finger = hex.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(":");
    Ok((text, finger))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_cert_shape() {
        assert!(one_cert("-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n"));
        assert!(!one_cert("-----BEGIN CERTIFICATE-----\nQUJD\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY-----\n"));
        assert!(!one_cert("-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n"));
    }

    #[test]
    fn der_time_reads_both_forms() {
        let utc = Tlv { tag: 0x17, body: b"250101000000Z", raw: &[] };
        assert_eq!(der_time(utc), Some(1_735_689_600.0));
        let general = Tlv { tag: 0x18, body: b"20500101000000Z", raw: &[] };
        assert_eq!(der_time(general), Some(2_524_608_000.0));
    }

    /// openssl 로 만든 CA·사이트 인증서로 확인. openssl 이 없으면 건너뜀
    #[test]
    fn checks_real_certificates() {
        let dir = std::env::temp_dir().join(format!("hsm-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ossl = |args: &str| {
            std::process::Command::new("openssl").args(args.split(' ')).current_dir(&dir).output().map(|o| o.status.success()).unwrap_or(false)
        };
        std::fs::write(dir.join("ca.cnf"), "[req]\ndistinguished_name=dn\nx509_extensions=v3\n[dn]\n[v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n").unwrap();
        std::fs::write(dir.join("site.ext"), "subjectAltName=IP:127.0.0.1\nauthorityKeyIdentifier=keyid\n").unwrap();
        if !ossl("version") {
            return;
        }
        for ca in ["ca", "other"] {
            assert!(ossl(&format!("req -x509 -newkey rsa:2048 -nodes -keyout {ca}.key -out {ca}.crt -days 90 -subj /CN=hsm-{ca} -config ca.cnf")));
        }
        assert!(ossl("req -newkey rsa:2048 -nodes -keyout site.key -out site.csr -subj /CN=localhost"));
        assert!(ossl("x509 -req -in site.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out site.crt -days 60 -extfile site.ext"));
        assert!(ossl("ecparam -name prime256v1 -genkey -noout -out ec.key"));
        assert!(ossl("req -x509 -key ec.key -out ec.crt -days 10 -subj /CN=ec"));
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let left = check_tls(&p("site.crt"), &p("site.key")).unwrap();
        assert!((58..=60).contains(&left), "{left}");
        assert!((8..=10).contains(&check_tls(&p("ec.crt"), &p("ec.key")).unwrap()));
        assert_eq!(check_tls(&p("site.crt"), &p("ca.key")).unwrap_err().0, "키가 인증서와 짝이 맞지 않음");
        assert_eq!(check_tls(&p("ec.crt"), &p("site.key")).unwrap_err().0, "키가 인증서와 짝이 맞지 않음");
        assert!(check_tls(&p("site.key"), &p("site.key")).unwrap_err().0.starts_with("인증서를 읽지 못함"));
        assert!(check_tls(&p("nope.crt"), &p("site.key")).unwrap_err().0.starts_with("인증서 파일이 없음"));
        let (pem, finger) = read_ca(&p("ca.crt"), &p("site.crt"), &p("site.key")).unwrap();
        assert!(pem.starts_with("-----BEGIN CERTIFICATE-----"));
        let want = std::process::Command::new("openssl").args(["x509", "-in", &p("ca.crt"), "-noout", "-fingerprint", "-sha256"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&want.stdout).trim().split('=').nth(1).unwrap(), finger);
        assert!(read_ca(&p("other.crt"), &p("site.crt"), &p("site.key")).unwrap_err().0.contains("서명되지 않음"));
        // ECDSA P-384(SHA-384)·Ed25519 CA 가 서명한 인증서, Ed25519 키 짝
        assert!(ossl("req -x509 -newkey ec -pkeyopt ec_paramgen_curve:secp384r1 -nodes -keyout ca384.key -out ca384.crt -days 90 -subj /CN=ca384 -config ca.cnf"));
        assert!(ossl("x509 -req -in site.csr -CA ca384.crt -CAkey ca384.key -CAcreateserial -out site384.crt -days 60 -sha384 -extfile site.ext"));
        assert!(read_ca(&p("ca384.crt"), &p("site384.crt"), &p("site.key")).is_ok());
        assert!(ossl("req -x509 -newkey ed25519 -nodes -keyout ca25519.key -out ca25519.crt -days 90 -subj /CN=ca25519 -config ca.cnf"));
        assert!(ossl("x509 -req -in site.csr -CA ca25519.crt -CAkey ca25519.key -CAcreateserial -out site25519.crt -days 60 -extfile site.ext"));
        assert!(read_ca(&p("ca25519.crt"), &p("site25519.crt"), &p("site.key")).is_ok());
        assert!(read_ca(&p("ca384.crt"), &p("site25519.crt"), &p("site.key")).unwrap_err().0.contains("서명되지 않음"));
        assert!(ossl("genpkey -algorithm ed25519 -out ed.key"));
        assert!(ossl("req -x509 -key ed.key -out ed.crt -days 10 -subj /CN=ed"));
        assert!(check_tls(&p("ed.crt"), &p("ed.key")).is_ok());
        assert_eq!(check_tls(&p("ed.crt"), &p("ca25519.key")).unwrap_err().0, "키가 인증서와 짝이 맞지 않음");
        assert!(read_ca(&p("site.crt"), &p("site.crt"), &p("site.key")).unwrap_err().0.contains("CA 인증서가 아님"));
        let mixed = std::fs::read_to_string(dir.join("ca.crt")).unwrap() + &std::fs::read_to_string(dir.join("ca.key")).unwrap();
        std::fs::write(dir.join("mixed.crt"), mixed).unwrap();
        assert!(read_ca(&p("mixed.crt"), &p("site.crt"), &p("site.key")).unwrap_err().0.contains("하나만 있어야 함"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
