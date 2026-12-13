"""Apache 설정 파일을 글자 그대로 두고 필요한 지시어만 고침. 주석, 들여쓰기, 모르는 지시어는 건드리지 않음."""
from __future__ import annotations

import re
from dataclasses import dataclass

from .util import HsmError

_WORD = re.compile(r'"((?:\\.|[^"\\])*)"|(\S+)')


def words(args: str) -> list[str]:
    return [m[1].replace('\\"', '"') if m[1] is not None else m[2] for m in _WORD.finditer(args)]


def quote(value) -> str:
    value = str(value)
    if re.search(r'["\r\n\0]', value) or value.endswith("\\"):
        raise HsmError(f"설정에 쓸 수 없는 글자가 있음: {value!r}")
    return f'"{value}"' if not value or re.search(r"[\s<>#']", value) or "/" in value else value


@dataclass
class Item:
    start: int
    end: int  # 이 줄 앞까지
    name: str
    args: str
    kind: str  # line, open, close
    parent: int | None  # 감싸는 구역의 차례. <IfModule> 같은 조건은 건너뜀


class Conf:
    def __init__(self, text: str):
        self.lines = text.split("\n")
        self._parse()

    def text(self) -> str:
        return "\n".join(self.lines)

    def _parse(self) -> None:
        self.items: list[Item] = []
        stack: list[tuple[int, bool]] = []
        i = 0
        while i < len(self.lines):
            start, full = i, self.lines[i].rstrip("\r")
            while full.endswith("\\") and i + 1 < len(self.lines):
                i += 1
                full = full[:-1] + " " + self.lines[i].rstrip("\r")
            i += 1
            full = full.strip()
            if not full or full.startswith("#"):
                continue
            parent = next((n for n, real in reversed(stack) if real), None)
            if m := re.fullmatch(r"</\s*(\w+)\s*>", full):
                self.items.append(Item(start, i, m[1].lower(), "", "close", parent))
                if stack:
                    stack.pop()
            elif m := re.fullmatch(r"<\s*(\w+)\s*(.*?)\s*>", full):
                stack.append((len(self.items), not m[1].lower().startswith("if")))
                self.items.append(Item(start, i, m[1].lower(), m[2], "open", parent))
            else:
                name, _, args = full.partition(" ") if " " in full else full.partition("\t")
                self.items.append(Item(start, i, name.lower(), args.strip(), "line", parent))

    def find(self, name: str, scope: int | None = None) -> list[int]:
        return [n for n, x in enumerate(self.items) if x.name == name.lower() and x.parent == scope and x.kind != "close"]

    def get(self, name: str, scope: int | None = None) -> list[str] | None:
        found = self.find(name, scope)
        return words(self.items[found[-1]].args) if found else None

    def close_of(self, scope: int) -> Item:
        depth = 0
        for x in self.items[scope:]:
            depth += {"open": 1, "close": -1}.get(x.kind, 0)
            if depth == 0:
                return x
        raise HsmError("닫히지 않은 구역이 설정 파일에 있음")

    def block(self, scope: int) -> str:
        return "\n".join(self.lines[self.items[scope].start:self.close_of(scope).end])

    def set(self, name: str, args: str | None, scope: int | None = None) -> None:
        """지시어를 하나만 남기고 값을 바꿈. args 가 None 이면 지움. scope 의 차례는 그대로임"""
        found = self.find(name, scope)
        if args is None and not found:
            return
        if found:
            last = self.items[found[-1]]
            indent = re.match(r"\s*", self.lines[last.start])[0]
            self.lines[last.start:last.end] = [] if args is None else [f"{indent}{name} {args}"]
            for n in reversed(found[:-1]):
                del self.lines[self.items[n].start:self.items[n].end]
        elif scope is None:
            self.append(f"{name} {args}")
        else:
            at = self.close_of(scope).start
            indent = re.match(r"\s*", self.lines[self.items[scope].start])[0]
            self.lines[at:at] = [f"{indent}    {name} {args}"]
        self._parse()

    def rename(self, scope: int, args: str) -> None:
        """구역을 여는 줄의 값을 바꿈"""
        x = self.items[scope]
        indent, name = re.match(r"(\s*)<\s*(\w+)", self.lines[x.start]).groups()
        self.lines[x.start:x.end] = [f"{indent}<{name} {args}>"]
        self._parse()

    def remove(self, scope: int) -> None:
        del self.lines[self.items[scope].start:self.close_of(scope).end]
        self._parse()

    def append(self, text: str) -> None:
        while self.lines and not self.lines[-1].strip():
            self.lines.pop()
        self.lines += [*text.split("\n"), ""]
        self._parse()

    def insert(self, scope: int, text: str) -> None:
        """구역의 끝에 여러 줄을 넣음"""
        at = self.close_of(scope).start
        self.lines[at:at] = text.split("\n")
        self._parse()
