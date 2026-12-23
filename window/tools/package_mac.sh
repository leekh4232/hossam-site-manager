#!/bin/sh
# 맥 전체 묶음: 창과 hsm 을 Hossam Site Manager.app 하나에 넣고 zip 을 만듦
# window/tools/package_mac.sh <Qt 폴더(예: ~/Qt/6.12.1/macos)> <빌드한 창 .app> <hsm 실행 파일> [나올 폴더(기본 dist)]
# - 묶음 안 위치는 PORTING.md 「묶음 안 위치」: Contents/MacOS/hsm, Contents/MacOS/Hossam Site Manager, Contents/Resources/hsm/assets
# - zip 이름과 안의 경로(Hossam Site Manager.app/Contents/MacOS/hsm)는 0.5.0 의 자동 업데이트(hsm/update.py)가 확인하므로 바꾸지 않음
# - macdeployqt 로 Qt 를 넣은 뒤 쓰지 않는 플러그인을 뺌. 창은 cocoa 플랫폼과 Fusion 스타일, Qt 에 들어 있는 PNG 읽기만 씀
#   styles(맥 스타일), imageformats(gif·ico·jpeg), iconengines(svg 아이콘), networkinformation
#   tls 는 「불편한 점 보내기」가 GitHub 에 HTTPS 로 연결할 때 쓰므로 맥에 든 보안 기능을 쓰는 securetransport 하나만 남김
# - svg 아이콘 플러그인만 쓰던 QtSvg 를 뺌. QtDBus 는 QtGui 가 링크하므로 둠
# - 릴리스는 macos-arm64 만 내므로 arm64 만 남김
set -e
qt=$1
built=$2
hsm=$3
out=${4:-dist}
here=$(cd "$(dirname "$0")/../.." && pwd)
name="Hossam Site Manager"
app="$out/$name.app"
c="$app/Contents"

rm -rf "$app"
mkdir -p "$out"
cp -R "$built" "$app"
"$qt/bin/macdeployqt" "$app"
rm -rf "$c/PlugIns/styles" "$c/PlugIns/imageformats" "$c/PlugIns/iconengines" "$c/PlugIns/networkinformation"
find "$c/PlugIns/tls" -type f ! -name libqsecuretransportbackend.dylib -delete
test -f "$c/PlugIns/tls/libqsecuretransportbackend.dylib"
rm -rf "$c/Frameworks/QtSvg.framework"
find "$c/Frameworks" "$c/PlugIns" -type f -perm -u+x | while read -r f; do
    if lipo -info "$f" 2>/dev/null | grep -q "Architectures in the fat file"; then
        lipo -thin arm64 "$f" -output "$f.thin" && mv "$f.thin" "$f"
    fi
done

cp "$hsm" "$c/MacOS/hsm"
mkdir -p "$c/Resources/hsm"
cp -R "$here/hsm/assets" "$c/Resources/hsm/assets"
find "$c/Resources/hsm/assets" -name '__pycache__' -prune -exec rm -rf {} +

# 서명이 없으면 Apple Silicon 에서 실행되지 않음. 개발자 인증서가 없으므로 임시 서명(ad-hoc)
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

zip="hossam-site-manager-macos-arm64.zip"
rm -f "$zip"
ditto -c -k --keepParent "$app" "$zip"
unzip -l "$zip" | grep -q "$name.app/Contents/MacOS/hsm$"
du -sh "$app" "$zip"
