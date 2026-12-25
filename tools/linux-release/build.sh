#!/bin/bash
# Linux에서 배포 파일을 만든다. cargo xtask linux가 가상 머신에서 부른다. podman과 rsync가 필요하다.
# 이 스크립트가 든 소스를 작업 폴더(기본 ~/cloudroom-release)의 src로 옮겨 빌드하고, 결과를 out에 둔다.
set -euo pipefail
source=$(cd "$(dirname "$0")/../.." && pwd)
work=${CLOUDROOM_RELEASE_DIR:-$HOME/cloudroom-release}
mkdir -p "$work/src" "$work/target"

# Containerfile이 바뀌었을 때만 이미지를 새로 만든다.
recipe=$source/tools/linux-release/Containerfile
image=localhost/cloudroom-build:$(sha256sum "$recipe" | cut -c1-12)
podman image exists "$image" || podman build -t "$image" -f "$recipe" "$(dirname "$recipe")"

# 내용이 바뀐 파일만 새로 써서 다음 빌드가 처음부터 다시 하지 않게 한다. target은 그대로 둔다.
rsync -rlp --checksum --delete --exclude=/target "$source/" "$work/src/"
rm -rf "$work/out"; mkdir -p "$work/out" "$work/src/target"

nice podman run --rm -v "$work/src:/src" -v "$work/target:/src/target" -v "$work/out:/out" \
    -v cargo-registry:/cargo/registry -v cargo-git:/cargo/git "$image" bash -euc '
    cargo build --locked --profile dist -p cloudroom-app
    cargo run --quiet --locked -p cloudroom-package -- linux --skip-build --out /out
    glibc=$(objdump -T target/dist/cloudroom-app | grep -o "GLIBC_[0-9.]*" | sort -Vu | tail -1)
    echo "필요한 glibc: ${glibc#GLIBC_} 이상"'
