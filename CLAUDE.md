# mallang-site-manager 작업 지침

이 저장소에서 일하는 AI와 사람이 지킬 규칙임. 빌드와 배포 방법은 README의 「개발」 절, 윈도우 쪽은 `WINDOWS-HANDOFF.md`와 `window/WINDOWS.md`에 있음

## 빌드 규칙

GitHub Actions(`.github/workflows/build.yml`)는 push한 커밋 메시지에 `build`가 있을 때만 맥·윈도우를 빌드함(2026-12-16 주인 결정)

### 빌드하는 경우

- 브랜치 push: 맨 끝 커밋 메시지에 `build`가 있으면 빌드함. 시험은 돌지 않음
- `v*` 태그 push: 태그가 가리키는 커밋 메시지에 `build`가 있으면 빌드하고 시험(pytest, cargo test, 관리 창 ctest)을 돌린 뒤 릴리스까지 함
- 수동 실행(Actions 화면의 Run workflow, `gh workflow run build.yml --ref <브랜치>`): 메시지와 상관없이 늘 빌드함. 「시험도 돌림」, 「맥만 빌드함」 입력값이 있음
- `build`가 없는 커밋은 태그가 붙어 있어도 빌드하지 않음

### 낱말 맞추기

- 검사는 GitHub의 `contains()`라 대소문자를 가리지 않는 부분 일치임
- `Build`, `BUILD`, `build.yml`, `rebuild`, `builder`, `빌드(build)`처럼 `build`가 든 글자는 모두 빌드를 부름
- 빌드를 원하지 않는 커밋에는 영문 `build`를 아예 쓰지 않음. 「빌드」(한글), 「워크플로」, 「CI」로 씀
- 워크플로 파일을 고친 커밋은 파일 이름 `build.yml`을 메시지에 쓰지 않음. 「CI 워크플로」로 적음
- 여러 커밋을 한 번에 push하면 맨 끝 커밋 메시지만 봄

### 릴리스 순서

1. `hsm/__init__.py`의 `__version__`, `rust/hsm/Cargo.toml`의 `version`, `rust/Cargo.lock`의 hsm 버전을 같은 번호로 올림. 태그 빌드가 앞의 두 값을 태그와 견줌
2. 마지막 커밋 메시지에 `build`를 넣음(예: `버전 0.6.1 build`)
3. 브랜치와 태그를 한 명령으로 함께 push함: `git push --atomic origin main v0.6.1`
4. 릴리스 워크플로가 끝나면 릴리스에 맥 zip과 윈도우 zip이 두 이름(`mallang-site-manager-*`, `hossam-site-manager-*`)으로 모두 4개 붙었는지 봄
5. 릴리스에 `latest.json`이 붙었는지 봄. 앱의 업데이트 확인이 이 파일만 읽으므로 없으면 새 버전을 찾지 못함. 워크플로가 함께 올림. 릴리스 글을 나중에 손으로 고치면 목록 파일의 바뀐 점과 어긋나므로 아래로 다시 만들어 올림

```sh
gh release download v0.6.1 -p '*.zip' -D 릴리스폴더
gh release view v0.6.1 --json body --jq .body > notes.md
python3 window/tools/release_manifest.py v0.6.1 릴리스폴더 notes.md
gh release upload v0.6.1 릴리스폴더/latest.json --clobber
```

### 두 번 돌지 않게

- 브랜치와 태그를 함께 push하면 push 이벤트가 둘 생김
- `gate` 작업이 브랜치 쪽 실행에서 같은 커밋에 `v*` 태그가 이미 올라가 있는지 보고(`git ls-remote`), 있으면 빌드를 건너뛰어 태그 쪽 실행에만 맡김
- 브랜치를 먼저 push하고 태그를 나중에 따로 push하면 둘 다 빌드함. 릴리스 때는 꼭 한 명령(`--atomic`)으로 함께 push함

### 윈도우 판 릴리스

- `build.yml` 맨 위 `RELEASE_WINDOWS`가 `"true"`면 윈도우 zip도 릴리스에 붙음
- 맥이나 윈도우의 빌드와 시험이 하나라도 실패하면 `RELEASE_WINDOWS`와 상관없이 릴리스하지 않음
- `"false"`면 윈도우 zip은 아티팩트로만 올라가고 맥 릴리스만 나감
- `hossam-site-manager-*.zip`과 그 안의 맨 위 폴더 이름(`Hossam Site Manager`)은 0.12.5까지의 자동 업데이트가 찾으므로 빼거나 바꾸지 않음. 새 앱은 `mallang-site-manager-*.zip`을 받음

## 시험

- 같은 시험은 최대 3번까지만 실행함. 3번 안에 결론이 나지 않으면 멈추고 본 것과 못 본 것을 그대로 적음
- 실행 시험은 임시 `HSM_DATA_DIR`, 실제와 다른 포트로 격리함. 실제 데이터 폴더, 자동 시작 등록, hosts 파일은 쓰지 않음
- 격리할 때 `CLAUDE_CONFIG_DIR`, `CODEX_HOME`을 지움. 남아 있으면 MCP 등록이 실제 설정에 씀

## 수정사항 문서 반영

> 앱 수정사항은 README.md와 앱 소개 웹 페이지까지만 반영함. HossamApps 카드와 블로그 글은 고치지 않고 총괄 팀장 똘똘이에게 넘김(2026-12-18 주인 결정)

고칠 두 곳과 똘똘이에게 넘길 한 곳은 아래와 같음

- README.md: 저장소 맨 위의 `README.md`
- 앱 소개 웹 페이지: https://hossam.kr/apps/mallang-site-manager/ , 원본은 [hossam-main](https://github.com/leekh4232/hossam-main) 저장소의 `apps/mallang-site-manager/` 폴더(2026-12-26에 이 저장소의 `docs/`에서 옮김)
- 블로그의 HossamApps 페이지: https://blog.hossam.kr/apps/ , 원본은 [hossam-main](https://github.com/leekh4232/hossam-main) 저장소의 `apps.json`에 있는 「말랑말랑 Site Manager」 카드와 카드 그림 `assets/apps/mallang-site-manager.jpg`(고치지 않고 똘똘이에게 넘김)
