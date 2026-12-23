#!/bin/sh
# Cloudroom을 이 사용자에게만 설치한다. 관리자 권한은 필요 없다.
#   ./install.sh                         설치 (이미 있으면 덮어쓴다)
#   ./install.sh --uninstall [--purge]   제거 (--purge: 설정, 기록, 로그인 정보도 지운다)
set -eu
id=com.cloudroom.desktop
data=${XDG_DATA_HOME:-$HOME/.local/share}
# 앱은 Cloudroom 폴더의 내용을 사용자 데이터 폴더(CloudroomData)로 옮기므로 그 이름은 쓰지 않는다.
app=$data/Cloudroom-app
entry=$data/applications/$id.desktop
icon=$data/icons/hicolor/512x512/apps/$id.png
refresh() { update-desktop-database "$data/applications" >/dev/null 2>&1 || true; }

case "$*" in
"")
    cd "$(dirname "$0")"
    mkdir -p "$app" "${entry%/*}" "${icon%/*}"
    cp cloudroom.png "$icon"
    cp cloudroom "$app/cloudroom.new"
    chmod 755 "$app/cloudroom.new"
    # 실행 중인 파일에는 덮어쓸 수 없어 이름을 바꿔 덮는다.
    mv -f "$app/cloudroom.new" "$app/cloudroom"
    cp install.sh "$app/install.sh"
    cat >"$entry" <<END
[Desktop Entry]
Type=Application
Name=Cloudroom
Comment=서로의 키보드와 마우스 소리를 함께 듣는 프로그램
Exec="$app/cloudroom"
Icon=$id
Terminal=false
Categories=Network;Chat;
StartupWMClass=$id
END
    refresh
    echo "Cloudroom을 설치했습니다. 앱 목록에서 실행할 수 있습니다. 이미 켜져 있었다면 종료하고 다시 실행해 주세요."
    echo "제거: \"$app/install.sh\" --uninstall"
    ;;
--uninstall | "--uninstall --purge")
    pkill -u "$(id -u)" -x cloudroom 2>/dev/null || true
    if [ "${2:-}" = --purge ]; then
        "$app/cloudroom" --forget-login 2>/dev/null || true
        rm -rf "$data/CloudroomData"
    fi
    rm -rf "$app"
    rm -f "$entry" "$icon" "$HOME/.config/autostart/Cloudroom.desktop"
    refresh
    if [ "${2:-}" = --purge ]; then echo "Cloudroom과 사용자 데이터를 지웠습니다."; else echo "Cloudroom을 제거했습니다. 설정과 기록은 $data/CloudroomData에 남아 있습니다."; fi
    ;;
*)
    echo "쓰는 법: ./install.sh [--uninstall [--purge]]" >&2
    exit 1
    ;;
esac
