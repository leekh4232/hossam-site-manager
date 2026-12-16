#!/bin/sh
# 맥 묶기 초안: 빌드한 .app 에 필요한 Qt 만 넣고 크기를 줄임
# window/tools/bundle_mac.sh <빌드한 .app> <Qt 폴더(예: ~/Qt/6.12.1/macos)>
# - macdeployqt 로 Qt 프레임워크와 플러그인을 넣음
# - 쓰지 않는 플러그인을 뺌. 창은 cocoa 플랫폼과 Fusion 스타일, Qt 에 들어 있는 PNG 읽기만 씀
#   styles(맥 스타일), imageformats(gif·ico·jpeg), iconengines(svg 아이콘), tls·networkinformation(창은 127.0.0.1 에 평문 HTTP 만 씀)
# - svg 아이콘 플러그인만 쓰던 QtSvg 를 뺌. QtDBus 는 QtGui 가 링크하므로 둠
# - 릴리스는 macos-arm64 만 내므로 arm64 만 남김
set -e
app=$1
qt=$2
"$qt/bin/macdeployqt" "$app"
c="$app/Contents"
rm -rf "$c/PlugIns/styles" "$c/PlugIns/imageformats" "$c/PlugIns/iconengines" "$c/PlugIns/tls" "$c/PlugIns/networkinformation"
rm -rf "$c/Frameworks/QtSvg.framework"
find "$c/Frameworks" "$c/PlugIns" -type f -perm -u+x | while read -r f; do
    if lipo -info "$f" 2>/dev/null | grep -q "Architectures in the fat file"; then
        lipo -thin arm64 "$f" -output "$f.thin" && mv "$f.thin" "$f"
    fi
done
codesign --force --deep --sign - "$app"
du -sh "$app"
