//! CA 와 사이트 인증서 만들기. 키는 ECDSA P-256 으로 만들고, 가져온 CA 는 RSA·P-256·P-384 를 받음.
//!
//! DER 는 여기서 직접 쓰고 서명만 RustCrypto 에 맡김. 키의 내용은 오류 글에 넣지 않음.

use crate::tls::*;
use crate::util::{HsmError, Result, now_secs, utc_iso};

/// macOS 는 이보다 긴 서버 인증서를 거부함
pub const MAX_DAYS: i64 = 825;
const CA_DAYS: i64 = 3650;

const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const OID_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x0f];
const OID_EXT_KEY_USAGE: &[u8] = &[0x55, 0x1d, 0x25];
const OID_SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
const OID_SUBJECT_KEY_ID: &[u8] = &[0x55, 0x1d, 0x0e];
const OID_AUTHORITY_KEY_ID: &[u8] = &[0x55, 0x1d, 0x23];

/// 새로 만든 인증서와 키(PEM)
pub struct Made {
    pub cert: String,
    pub key: String,
}

// ---- DER·PEM 쓰기

fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut out = vec![tag];
    if body.len() < 0x80 {
        out.push(body.len() as u8);
    } else {
        let len = body.len().to_be_bytes();
        let len = int_bytes(&len);
        out.push(0x80 | len.len() as u8);
        out.extend_from_slice(len);
    }
    out.extend(body);
    out
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    der(0x30, parts)
}

fn oid(id: &[u8]) -> Vec<u8> {
    der(0x06, &[id])
}

fn bit_string(body: &[u8]) -> Vec<u8> {
    der(0x03, &[&[0], body])
}

fn time(t: f64) -> Vec<u8> {
    let digits: String = utc_iso(t)[..19].chars().filter(char::is_ascii_digit).collect();
    // RFC 5280: 2049년까지는 두 자리 연도(UTCTime)
    if digits.as_str() < "2050" { der(0x17, &[digits[2..].as_bytes(), b"Z"]) } else { der(0x18, &[digits.as_bytes(), b"Z"]) }
}

fn extension_der(id: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
    let critical: &[u8] = if critical { &[0x01, 0x01, 0xff] } else { &[] };
    seq(&[&oid(id), critical, &der(0x04, &[value])])
}

fn pem(label: &str, data: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in data.chunks(48) {
        for c in line.chunks(3) {
            let n = c.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - c.len()));
            for i in 0..4 {
                out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
            }
        }
        out.push('\n');
    }
    out + &format!("-----END {label}-----\n")
}

// ---- 키

enum Signer {
    P256(p256::ecdsa::SigningKey),
    P384(p384::ecdsa::SigningKey),
    Rsa(Box<rsa::PrivateKey>),
}

impl Signer {
    fn alg(&self) -> &'static [u8] {
        match self {
            Signer::P256(_) => ECDSA_SHA256,
            Signer::P384(_) => ECDSA_SHA384,
            Signer::Rsa(_) => SHA256_RSA,
        }
    }

    /// AlgorithmIdentifier. RSA 만 NULL 인자가 붙음
    fn alg_der(&self) -> Vec<u8> {
        let null: &[u8] = if matches!(self, Signer::Rsa(_)) { &[0x05, 0x00] } else { &[] };
        seq(&[&oid(self.alg()), null])
    }

    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>> {
        use p256::ecdsa::signature::hazmat::PrehashSigner;
        let sig = match self {
            Signer::P256(k) => {
                let s: Option<p256::ecdsa::Signature> = k.sign_prehash(&hash::<sha2::Sha256>(msg)).ok();
                s.map(|s| s.to_der().as_bytes().to_vec())
            }
            Signer::P384(k) => {
                let s: Option<p384::ecdsa::Signature> = k.sign_prehash(&hash::<sha2::Sha384>(msg)).ok();
                s.map(|s| s.to_der().as_bytes().to_vec())
            }
            Signer::Rsa(k) => k.pkcs1v15_sign::<sha2::Sha256>(msg).ok(),
        };
        sig.ok_or_else(|| HsmError("서명하지 못함".into()))
    }
}

/// RSAPrivateKey(version, n, e, d, p, q, …)
fn rsa_signer(der: &[u8]) -> Option<Signer> {
    let v = items(tlv(der)?.0.body)?;
    let n = |i: usize| v.get(i).map(|t| rsa::BoxedUint::from_be_slice_vartime(int_bytes(t.body)));
    Some(Signer::Rsa(Box::new(rsa::PrivateKey::from_components(n(1)?, n(2)?, n(3)?, vec![n(4)?, n(5)?]).ok()?)))
}

/// ECPrivateKey(version, 키, [0] 곡선, [1] 공개 키). PKCS#8 이면 곡선은 바깥에 있음
fn ec_signer(der: &[u8], curve: Option<&[u8]>) -> Option<Signer> {
    let v = items(tlv(der)?.0.body)?;
    let curve = match curve {
        Some(c) => c,
        None => tlv(v.iter().find(|t| t.tag == 0xa0)?.body)?.0.body,
    };
    let secret = v.get(1)?.body;
    match curve {
        OID_P256 => p256::ecdsa::SigningKey::from_slice(secret).ok().map(Signer::P256),
        OID_P384 => p384::ecdsa::SigningKey::from_slice(secret).ok().map(Signer::P384),
        _ => None,
    }
}

fn read_signer(text: &str) -> Option<Signer> {
    let (label, headers, der) = pem_blocks(text).into_iter().find(|(l, _, _)| l.ends_with("PRIVATE KEY"))?;
    if headers.iter().any(|h| h.contains("ENCRYPTED")) {
        return None;
    }
    let der = der?;
    match label.as_str() {
        "RSA PRIVATE KEY" => rsa_signer(&der),
        "EC PRIVATE KEY" => ec_signer(&der, None),
        "PRIVATE KEY" => {
            let v = items(tlv(&der)?.0.body)?;
            let alg = items(v.get(1)?.body)?;
            let inner = v.get(2)?.body;
            match alg.first()?.body {
                OID_RSA => rsa_signer(inner),
                OID_EC => ec_signer(inner, Some(alg.get(1)?.body)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// 새 P-256 키: 서명 도구, SubjectPublicKeyInfo, PKCS#8 PEM
fn new_key() -> Result<(Signer, Vec<u8>, String)> {
    let (key, secret) = loop {
        let mut secret = [0u8; 32];
        random(&mut secret)?;
        // 곡선의 차수를 넘는 값(거의 없음)이면 다시 뽑음
        if let Ok(k) = p256::ecdsa::SigningKey::from_slice(&secret) {
            break (k, secret);
        }
    };
    let public = bit_string(key.verifying_key().to_sec1_point(false).as_bytes());
    let alg = seq(&[&oid(OID_EC), &oid(OID_P256)]);
    let ec = seq(&[&[0x02, 0x01, 0x01], &der(0x04, &[&secret]), &der(0xa1, &[&public])]);
    let pkcs8 = seq(&[&[0x02, 0x01, 0x00], &alg, &der(0x04, &[&ec])]);
    Ok((Signer::P256(key), seq(&[&alg, &public]), pem("PRIVATE KEY", &pkcs8)))
}

fn random(out: &mut [u8]) -> Result<()> {
    getrandom::fill(out).map_err(|e| HsmError(format!("난수를 만들지 못함: {e}")))
}

// ---- 인증서

fn common_name(name: &str) -> Vec<u8> {
    seq(&[&der(0x31, &[&seq(&[&oid(OID_COMMON_NAME), &der(0x0c, &[name.as_bytes()])])])])
}

/// 인증서 주체의 이름(CN)
pub fn name_of(cert: &Cert) -> Option<String> {
    items(tlv(cert.subject)?.0.body)?.iter().find_map(|set| {
        let pair = items(tlv(set.body)?.0.body)?;
        (pair.first()?.body == OID_COMMON_NAME).then(|| String::from_utf8_lossy(pair[1].body).into_owned())
    })
}

/// 공개 키의 식별자(RFC 7093 의 SHA-256 앞 20바이트)
fn key_id(spki: &[u8]) -> Vec<u8> {
    let public = tlv(spki).and_then(|(t, _)| spki_parts(t)).map_or(spki, |p| p.2);
    hash::<sha2::Sha256>(public)[..20].to_vec()
}

fn certificate(signer: &Signer, issuer: &[u8], subject: &[u8], valid: (f64, f64), spki: &[u8], extensions: &[Vec<u8>]) -> Result<Vec<u8>> {
    let mut serial = [0u8; 16];
    random(&mut serial)?;
    serial[0] = serial[0] & 0x7f | 0x40; // 양수이고 앞이 0 이 아니게 함
    let alg = signer.alg_der();
    let tbs = seq(&[
        &[0xa0, 0x03, 0x02, 0x01, 0x02], // v3
        &der(0x02, &[&serial]),
        &alg,
        issuer,
        &seq(&[&time(valid.0), &time(valid.1)]),
        subject,
        spki,
        &der(0xa3, &[&seq(&[&extensions.concat()])]),
    ]);
    let signature = signer.sign(&tbs)?;
    Ok(seq(&[&tbs, &alg, &bit_string(&signature)]))
}

/// 시작은 기기 사이의 시계 차이를 보아 한 시간 앞으로 잡음. 끝의 1초를 빼 날 수를 넘지 않게 함
fn validity(days: i64) -> (f64, f64) {
    let start = now_secs().floor() - 3600.0;
    (start, start + (days * 86400 - 1) as f64)
}

pub fn new_ca(name: &str) -> Result<Made> {
    let (signer, spki, key) = new_key()?;
    let subject = common_name(name);
    let extensions = [
        extension_der(OID_BASIC_CONSTRAINTS, true, &seq(&[&[0x01, 0x01, 0xff], &[0x02, 0x01, 0x00]])),
        extension_der(OID_KEY_USAGE, true, &[0x03, 0x02, 0x01, 0x06]), // keyCertSign, cRLSign
        extension_der(OID_SUBJECT_KEY_ID, false, &der(0x04, &[&key_id(&spki)])),
    ];
    let cert = certificate(&signer, &subject, &subject, validity(CA_DAYS), &spki, &extensions)?;
    Ok(Made { cert: pem("CERTIFICATE", &cert), key })
}

/// 서명할 준비가 된 CA
pub struct Authority {
    der: Vec<u8>,
    signer: Signer,
}

/// CA 인증서와 키를 읽음. 짝이 맞고 지금 CA 로 쓸 수 있는지 확인함
pub fn load_ca(cert: &str, key: &str) -> Result<Authority> {
    let der = load_cert(cert)?;
    need("키", key)?;
    let ca = parse_cert(&der).expect("load_cert 가 확인함");
    if !ca.is_ca || extension(&ca, OID_KEY_USAGE).and_then(|v| bits(tlv(v)?.0)).is_some_and(|b| b.first().is_none_or(|b| b & 0x04 == 0)) {
        crate::bail!("다른 인증서에 서명할 수 있는 CA 인증서가 아님: {cert}");
    }
    if !signed_by(&ca, &ca) {
        crate::bail!("스스로 서명한 최상위 CA 가 아니거나 지원하지 않는 서명 방식임: {cert}");
    }
    if ca.not_after <= now_secs() {
        crate::bail!("CA 인증서가 만료됨: {cert}");
    }
    let Some(signer) = read_signer(&String::from_utf8_lossy(&std::fs::read(key)?)) else {
        crate::bail!("CA 키를 읽지 못함(암호 없는 PEM, RSA·P-256·P-384 키여야 함): {key}");
    };
    if matches!(&signer, Signer::Rsa(k) if rsa::traits::PublicKeyParts::size(k.as_ref()) < 256) {
        crate::bail!("2048비트보다 짧은 RSA CA 는 macOS 가 거부함: {cert}");
    }
    let probe = b"hsm";
    if !verify(ca.spki, signer.alg(), probe, &signer.sign(probe)?) {
        crate::bail!("키가 인증서와 짝이 맞지 않음");
    }
    Ok(Authority { der, signer })
}

/// hosts 는 IP 나 도메인 이름. CA 보다 오래가지 않게 함
pub fn new_cert(ca: &Authority, name: &str, hosts: &[String], days: i64) -> Result<Made> {
    let issuer = parse_cert(&ca.der).expect("load_ca 가 확인함");
    let (_, spki, key) = new_key()?;
    let names: Vec<Vec<u8>> = hosts
        .iter()
        .map(|h| match h.parse() {
            Ok(std::net::IpAddr::V4(ip)) => der(0x87, &[&ip.octets()]),
            Ok(std::net::IpAddr::V6(ip)) => der(0x87, &[&ip.octets()]),
            Err(_) => der(0x82, &[h.as_bytes()]),
        })
        .collect();
    let mut extensions = vec![
        extension_der(OID_BASIC_CONSTRAINTS, true, &seq(&[])),
        extension_der(OID_KEY_USAGE, true, &[0x03, 0x02, 0x07, 0x80]), // digitalSignature
        extension_der(OID_EXT_KEY_USAGE, false, &seq(&[&oid(OID_SERVER_AUTH)])),
        extension_der(OID_SUBJECT_ALT_NAME, false, &seq(&[&names.concat()])),
        extension_der(OID_SUBJECT_KEY_ID, false, &der(0x04, &[&key_id(&spki)])),
    ];
    if let Some((id, _)) = extension(&issuer, OID_SUBJECT_KEY_ID).and_then(tlv) {
        extensions.push(extension_der(OID_AUTHORITY_KEY_ID, false, &seq(&[&der(0x80, &[id.body])])));
    }
    let (start, end) = validity(days);
    let cert = certificate(&ca.signer, issuer.subject, &common_name(name), (start, end.min(issuer.not_after)), &spki, &extensions)?;
    if !parse_cert(&cert).is_some_and(|c| signed_by(&c, &issuer)) {
        crate::bail!("발급한 인증서의 서명을 확인하지 못해 저장하지 않음");
    }
    Ok(Made { cert: pem("CERTIFICATE", &cert), key })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 파일로 쓰고 다시 읽어 사이트 검사(check_tls, read_ca)까지 통과하는지 봄
    #[test]
    fn issues_usable_certificates() {
        let dir = std::env::temp_dir().join(format!("hsm-issue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, made: &Made| {
            let path = |ext: &str| dir.join(format!("{name}.{ext}")).to_string_lossy().into_owned();
            std::fs::write(path("crt"), &made.cert).unwrap();
            std::fs::write(path("key"), &made.key).unwrap();
            (path("crt"), path("key"))
        };
        let (ca, ca_key) = save("ca", &new_ca("시험 CA").unwrap());
        let authority = load_ca(&ca, &ca_key).unwrap();
        let hosts: Vec<String> = ["localhost", "127.0.0.1", "192.168.128.7"].map(String::from).to_vec();
        let (cert, key) = save("site", &new_cert(&authority, "site", &hosts, MAX_DAYS).unwrap());
        assert_eq!(check_tls(&cert, &key).unwrap(), MAX_DAYS - 1);
        read_ca(&ca, &cert, &key).unwrap();
        let der = load_cert(&cert).unwrap();
        let parsed = parse_cert(&der).unwrap();
        assert_eq!(crate::tls::hosts(&parsed), hosts);
        assert_eq!(name_of(&parsed).as_deref(), Some("site"));
        assert_eq!(load_ca(&ca, &key).err().unwrap().0, "키가 인증서와 짝이 맞지 않음");
        assert!(load_ca(&cert, &key).err().unwrap().0.contains("CA 인증서가 아님"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
