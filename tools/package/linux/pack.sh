#!/bin/bash
# .deb와 .rpm을 만든다. dpkg-deb와 rpmbuild가 필요하다: pack.sh <cloudroom과 cloudroom.png가 있는 폴더> <버전> <결과 파일 이름(확장자 없이)>
set -euo pipefail
source=$1 version=$2 out=$3
id=com.cloudroom.desktop
comment="서로의 키보드와 마우스 소리를 함께 듣는 프로그램"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

root=$work/root
install -D -m 755 "$source/cloudroom" "$root/usr/bin/cloudroom"
install -D -m 644 "$source/cloudroom.png" "$root/usr/share/icons/hicolor/512x512/apps/$id.png"
install -D -m 644 /dev/stdin "$root/usr/share/applications/$id.desktop" <<END
[Desktop Entry]
Type=Application
Name=Cloudroom
Comment=$comment
Exec=/usr/bin/cloudroom
Icon=$id
Terminal=false
Categories=Network;Chat;
StartupWMClass=$id
END

cp -r "$root" "$work/deb"
mkdir "$work/deb/DEBIAN"
cat >"$work/deb/DEBIAN/control" <<END
Package: cloudroom
Version: $version
Architecture: amd64
Maintainer: Cloudroom
Section: net
Priority: optional
Installed-Size: $(du -sk "$root" | cut -f1)
Depends: ca-certificates, libc6 (>= 2.35), libgcc-s1, libasound2t64 | libasound2, libegl1, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, libwayland-egl1, xdg-utils, pkexec | policykit-1, gnome-keyring | org.freedesktop.secrets
Description: $comment
END
dpkg-deb --root-owner-group -Zxz -b "$work/deb" "$out.deb" >/dev/null

# 실행 파일이 직접 쓰는 라이브러리는 rpmbuild가 찾아 적는다. 실행 중에 여는 것만 여기 적는다.
cat >"$work/cloudroom.spec" <<END
Name: cloudroom
Version: $version
Release: 1
Summary: $comment
License: Unspecified
Requires: ca-certificates
Requires: libEGL.so.1()(64bit)
Recommends: libwayland-client.so.0()(64bit)
Recommends: libwayland-egl.so.1()(64bit)
Recommends: xdg-utils
Recommends: polkit
%description
$comment
%install
cp -a $root/. %{buildroot}
%files
%attr(0755, root, root) /usr/bin/cloudroom
%attr(0644, root, root) /usr/share/applications/$id.desktop
%attr(0644, root, root) /usr/share/icons/hicolor/512x512/apps/$id.png
END
rpmbuild -bb --quiet --target x86_64 --define "_topdir $work/rpm" --define "_binary_payload w6.xzdio" \
    --define "debug_package %{nil}" --define "__os_install_post %{nil}" --define "_build_id_links none" "$work/cloudroom.spec"
cp "$work"/rpm/RPMS/x86_64/*.rpm "$out.rpm"
