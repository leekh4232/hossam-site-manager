"""두 폴더의 같은 이름 그림을 화소 단위로 비교함. 다른 화소를 빨갛게 칠한 그림을 diff 폴더에 남김.

python compare.py <python 폴더> <c++ 폴더> <diff 폴더>
"""
import sys
from pathlib import Path

from PIL import Image, ImageChops

a_dir, b_dir, d_dir = map(Path, sys.argv[1:4])
d_dir.mkdir(parents=True, exist_ok=True)
for a_path in sorted(a_dir.glob("*.png")):
    b_path = b_dir / a_path.name
    if not b_path.exists():
        print(f"{a_path.stem}: C++ 쪽 그림 없음")
        continue
    a, b = Image.open(a_path).convert("RGB"), Image.open(b_path).convert("RGB")
    if a.size != b.size:
        print(f"{a_path.stem}: 크기 다름 {a.size} / {b.size}")
        w, h = max(a.width, b.width), max(a.height, b.height)
        a2, b2 = Image.new("RGB", (w, h)), Image.new("RGB", (w, h))
        a2.paste(a), b2.paste(b)
        a, b = a2, b2
    diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 0 else 0)
    count = sum(1 for v in diff.getdata() if v)
    total = a.width * a.height
    print(f"{a_path.stem}: 다른 화소 {count} / {total} ({count * 100 / total:.3f}%)")
    if count:
        red = Image.new("RGB", a.size, (255, 0, 0))
        Image.composite(red, a.point(lambda v: v // 3 + 170), diff).save(d_dir / a_path.name)
