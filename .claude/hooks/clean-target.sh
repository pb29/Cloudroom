#!/usr/bin/env bash
# cargo로 빌드·시험·실행한 뒤 target에서 "확실히 더 쓰이지 않는 파일"만 지운다 (tools/clean).
# PostToolUse 훅이 도구 입력(JSON)을 표준 입력으로 준다. 도구 호출을 막지 않도록 어떤 경우에도 0으로 끝난다.
# - cargo build/test/run/check/rustc를 돌린 호출이 아니면 아무것도 하지 않는다.
# - 정리 도구가 아직 빌드되어 있지 않으면 아무것도 하지 않는다. (cargo build -p cloudroom-clean 으로 한 번 만든다)
# - 이 스크립트는 cargo를 부르지 않는다. 이미 빌드된 실행 파일만 돌린다.
input="$(cat 2>/dev/null)"
printf '%s' "$input" | grep -Eq 'cargo[[:space:]]+(-q[[:space:]]+)?(\+[A-Za-z0-9._-]+[[:space:]]+)?(build|test|run|check|rustc)([[:space:]\\"]|$)' || exit 0
root="${CLAUDE_PROJECT_DIR:-$(pwd)}"
for tool in "$root/target/debug/cloudroom-clean.exe" "$root/target/debug/cloudroom-clean"; do
  if [ -x "$tool" ]; then
    (cd "$root" && "$tool" --quiet 2>/dev/null)
    break
  fi
done
exit 0
