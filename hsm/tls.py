"""인증서 파일 검사. 외부 라이브러리 없이 표준 ssl 모듈만 씀."""
from __future__ import annotations

import hashlib
import re
import ssl
import time
from pathlib import Path

from .util import HsmError

_ONE_CERT = re.compile(r"-----BEGIN CERTIFICATE-----\r?\n(?:[A-Za-z0-9+/=]{1,76}\r?\n)+-----END CERTIFICATE-----\s*")


def _need(what: str, path: str) -> None:
    if not Path(path).is_file():
        raise HsmError(f"{what} 파일이 없음: {path}")


def check_tls(cert: str, key: str) -> int:
    """만료까지 남은 날. 쓸 수 없으면 HsmError"""
    _need("인증서", cert)
    _need("키", key)
    try:
        # 표준 모듈에서 만료일을 읽는 길이 이것뿐임. 밑줄로 시작하지만 Python 2.6 부터 있음
        info = ssl._ssl._test_decode_cert(cert)
    except (ssl.SSLError, OSError):
        raise HsmError(f"인증서를 읽지 못함(PEM 형식이어야 함): {cert}") from None
    try:
        # 암호가 걸린 키면 터미널에 묻지 않고 실패하게 빈 암호를 줌
        ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER).load_cert_chain(cert, key, password="")
    except (ssl.SSLError, OSError) as e:
        if "MISMATCH" in str(e).upper():
            raise HsmError("키가 인증서와 짝이 맞지 않음") from None
        raise HsmError(f"키를 읽지 못함(암호 없는 PEM 이어야 함): {key}") from None
    left = ssl.cert_time_to_seconds(info["notAfter"]) - time.time()
    if left <= 0:
        raise HsmError(f"인증서가 만료됨: {cert}")
    return int(left // 86400)


def read_ca(ca: str, cert: str, key: str) -> tuple[str, str]:
    """휴대폰에 넘길 공개 CA 의 (내용, SHA-256 지문). 바깥에 그대로 내보내므로 인증서 하나만 든 파일만 받음"""
    _need("CA 인증서", ca)
    text = Path(ca).read_text("utf-8", "replace")
    if not _ONE_CERT.fullmatch(text):
        raise HsmError(f"CA 파일에는 인증서 하나만 있어야 함: {ca}")
    client = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    client.check_hostname = False
    try:
        client.load_verify_locations(cadata=text)
    except ssl.SSLError:
        raise HsmError(f"CA 인증서를 읽지 못함: {ca}") from None
    if client.cert_store_stats()["x509_ca"] != 1:
        raise HsmError(f"CA 인증서가 아님: {ca}")
    # 메모리 안에서 실제로 연결해 보아 이 CA 로 사이트 인증서가 확인되는지 봄
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.load_cert_chain(cert, key, password="")
    a, b = ssl.MemoryBIO(), ssl.MemoryBIO()
    ends = [client.wrap_bio(a, b), server.wrap_bio(b, a, server_side=True)]
    for end in ends * 2:
        try:
            end.do_handshake()
        except ssl.SSLWantReadError:
            pass
        except ssl.SSLError:
            raise HsmError("사이트 인증서가 이 CA 로 서명되지 않음") from None
    digest = hashlib.sha256(ssl.PEM_cert_to_DER_cert(text.strip())).hexdigest().upper()
    return text, ":".join(digest[i:i + 2] for i in range(0, 64, 2))
