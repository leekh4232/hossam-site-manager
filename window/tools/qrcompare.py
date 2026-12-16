"""C++ qrModules 와 segno.make(text, micro=False) 를 칸 단위로 견줌.

쓰는 법: python qrcompare.py <qrcheck 실행 파일>
"""
import random
import subprocess
import sys

import segno


def samples():
    rnd = random.Random(7)
    out = []
    # 공유 화면이 실제로 만드는 꼴: 사이트 주소와 CA 인증서 주소
    for _ in range(150):
        host = f"192.168.{rnd.randint(0, 255)}.{rnd.randint(1, 254)}"
        port = rnd.choice([80, 443, 4480, 8000, 8080, rnd.randint(1024, 65535)])
        scheme = rnd.choice(["http", "https"])
        out.append(f"{scheme}://{host}:{port}/")
        out.append(f"http://{host}:{rnd.randint(1024, 65535)}/ca.crt")
    out += [f"http://10.0.0.{i}:9902/" for i in range(1, 30)]
    out += ["http://macbook.local:8080/", "https://hossam-mac-studio.local:8443/"]
    # 길이·글자 종류가 다른 글(버전·모드·오류 정정 수준이 바뀜)
    for n in range(1, 400, 7):
        out.append("".join(rnd.choice("abcdefghijklmnopqrstuvwxyz0123456789/:.-_?=&") for _ in range(n)))
    out += ["0123456789" * k for k in (1, 5, 30)]
    out += ["HELLO WORLD $%*+-./:" * k for k in (1, 4, 20)]
    out += ["café", "안녕하세요 http://192.168.0.2:8080/"]
    return out


def main():
    texts = samples()
    res = subprocess.run([sys.argv[1]], input="\n".join(texts) + "\n", capture_output=True, text=True, check=True)
    blocks = res.stdout.strip("\n").split("\n\n")
    bad = 0
    for text, block in zip(texts, blocks, strict=True):
        q = segno.make(text, micro=False)
        want = ["".join("1" if c else "0" for c in row) for row in q.matrix]
        got = block.split("\n")
        if got != want:
            bad += 1
            diff = sum(a != b for wr, gr in zip(want, got) for a, b in zip(wr, gr)) if len(got) == len(want) else "크기 다름"
            print(f"다름: {text!r} 버전 {q.version} 수준 {q.error} 마스크 {q.mask} 칸 {diff}")
    print(f"{len(texts)}개 중 {len(texts) - bad}개 같음")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
