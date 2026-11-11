#!/bin/sh
# GPUI 클라이언트의 끝에서 끝까지 점검을 한 번에 돌린다 (macOS).
# 빈 HOME과 로컬 서버를 만들어 쓰므로 실제 설정과 실제 서버는 건드리지 않는다. 창이 잠깐씩 뜬다.
#   tools/e2e.sh [저장폴더]
# 저장폴더에 장면별 PNG가 남는다. 주지 않으면 임시 폴더를 쓴다.
set -eu
cd "$(dirname "$0")/.."
OUT="${1:-$(mktemp -d -t cloudroom-e2e)}"
mkdir -p "$OUT"
PORT="${CLOUDROOM_E2E_PORT:-58231}"
SERVER="http://localhost:$PORT"

cargo build -q -p cloudroom-server
cargo build -q -p cloudroom-app --example e2e_settings --example e2e_shell --example e2e_session --example e2e_account
cargo build -q -p cloudroom-core --example e2e_peer

# 점검마다 새 HOME을 쓴다. 게스트로 홈에서 시작하게 한다.
home() {
  dir="$OUT/home-$1"
  rm -rf "$dir"
  mkdir -p "$dir/Library/Application Support/Cloudroom"
  printf '{"serverUrl":"%s","isGuest":true,"nickname":"수줍은 수달"}\n' "$SERVER" > "$dir/Library/Application Support/Cloudroom/settings.json"
  printf '%s' "$dir"
}

echo "== guest_rejoin (리듀서와 로컬 서버)"
cargo test -q -p cloudroom-core --test guest_rejoin 2>&1 | grep -E "test result|panicked" || true

echo "== e2e_settings (서버 없이)"
HOME="$(home settings)" target/debug/examples/e2e_settings "$OUT/settings" 2>&1 | grep -E "PASS|FAIL|panicked" || true

echo "== e2e_shell (서버 없이)"
HOME="$(home shell)" target/debug/examples/e2e_shell 2>&1 | grep -E "PASS|FAIL|panicked" || true

mkdir -p "$OUT/session" "$OUT/server-data"
PORT="$PORT" CLOUDROOM_DATA="$OUT/server-data" target/debug/cloudroom-server > "$OUT/server.log" 2>&1 &
SERVER_PID=$!
trap 'kill $SERVER_PID 2>/dev/null || true' EXIT
sleep 1

echo "== e2e_account (로컬 서버: 가입, 로그아웃, 로그인, 별명, 게스트)"
ACCOUNT_HOME="$OUT/home-account"
rm -rf "$ACCOUNT_HOME"
mkdir -p "$ACCOUNT_HOME/Library/Application Support/Cloudroom"
printf '{"serverUrl":"%s"}\n' "$SERVER" > "$ACCOUNT_HOME/Library/Application Support/Cloudroom/settings.json"
HOME="$ACCOUNT_HOME" target/debug/examples/e2e_account "$OUT/account" 2>&1 | grep -E "PASS|FAIL|panicked" || true

echo "== e2e_session (로컬 서버와 상대역)"
target/debug/examples/e2e_peer "$SERVER" "$OUT/session" > "$OUT/peer.log" 2>&1 &
HOME="$(home session)" target/debug/examples/e2e_session "$OUT/session" "$SERVER_PID" 2>&1 | grep -E "PASS|FAIL|SKIP|panicked" || true
wait 2>/dev/null || true
echo "장면: $OUT"
