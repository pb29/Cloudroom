#!/bin/sh
# GPUI 클라이언트의 끝에서 끝까지 점검을 한 번에 돌린다 (macOS).
# 빈 HOME과 로컬 서버를 만들어 쓰므로 실제 설정과 실제 서버는 건드리지 않는다. 창이 잠깐씩 뜬다.
#   tools/e2e.sh [저장폴더]
# 저장폴더에 장면별 PNG와 점검별 기록(*.log)이 남는다. 주지 않으면 임시 폴더를 쓴다.
# 확인이 하나라도 실패하면 종료 코드 1로 끝난다.
set -eu
cd "$(dirname "$0")/.."
OUT="${1:-$(mktemp -d -t cloudroom-e2e)}"
mkdir -p "$OUT"
PORT="${CLOUDROOM_E2E_PORT:-58231}"
export CLOUDROOM_NO_VAULT=1   # 임시 HOME으로 돌리는 점검이 진짜 로그인 토큰이 든 보안 저장소를 건드리지 않게 한다.
SERVER="http://localhost:$PORT"

cargo build -q -p cloudroom-server
cargo build -q -p cloudroom-app --example e2e_settings --example e2e_shell --example e2e_session --example e2e_account --example soak
cargo build -q -p cloudroom-core --example e2e_peer

# 점검마다 새 HOME을 쓴다. 게스트로 홈에서 시작하게 한다.
home() {
  dir="$OUT/home-$1"
  rm -rf "$dir"
  mkdir -p "$dir/Library/Application Support/Cloudroom"
  printf '{"serverUrl":"%s","isGuest":true,"nickname":"수줍은 수달"}\n' "$SERVER" > "$dir/Library/Application Support/Cloudroom/settings.json"
  printf '%s' "$dir"
}

FAILED=0
# 점검 하나를 돌려 결과 줄만 보여 준다. 종료 코드가 0이 아니거나 FAIL, panicked 줄이 있으면 실패로 센다.
#   run <이름> <명령...>
run() {
  name="$1"
  shift
  log="$OUT/$name.log"
  rc=0
  "$@" > "$log" 2>&1 || rc=$?
  grep -E "PASS|FAIL|SKIP|RESULT|test result|panicked" "$log" || true
  if [ "$rc" -ne 0 ] || grep -qE "FAIL|panicked" "$log"; then
    FAILED=1
    echo "실패: $name (종료 코드 $rc, 기록 $log)"
  fi
}

echo "== guest_rejoin (리듀서와 로컬 서버)"
run guest_rejoin cargo test -q -p cloudroom-core --test guest_rejoin

echo "== e2e_settings (서버 없이)"
run e2e_settings env HOME="$(home settings)" target/debug/examples/e2e_settings "$OUT/settings"

echo "== e2e_shell (서버 없이)"
run e2e_shell env HOME="$(home shell)" target/debug/examples/e2e_shell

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
run e2e_account env HOME="$ACCOUNT_HOME" target/debug/examples/e2e_account "$OUT/account"

echo "== 켤 때 구름으로 돌아오기 (구름 안에서 프로세스를 죽인 뒤 다시 켠다)"
RESUME_HOME="$(home resume)"
rm -rf "$OUT/resume"
HOME="$RESUME_HOME" target/debug/examples/soak 60 --create "$OUT/resume" > "$OUT/resume-first.log" 2>&1 &
FIRST=$!
tries=0
while [ ! -s "$OUT/resume/code.txt" ] && [ $tries -lt 100 ]; do sleep 0.2; tries=$((tries + 1)); done
sleep 2
kill -9 $FIRST 2>/dev/null || true
wait $FIRST 2>/dev/null || true
CODE="$(cat "$OUT/resume/code.txt" 2>/dev/null || true)"
HOME="$RESUME_HOME" target/debug/examples/soak 6 > "$OUT/resume-second.log" 2>&1 || true
if [ -n "$CODE" ] && grep -q "view=Session code=$CODE" "$OUT/resume-second.log"; then
  echo "PASS 다시 켜면 같은 구름($CODE)으로 돌아옴"
else
  FAILED=1
  echo "FAIL 다시 켜면 같은 구름으로 돌아옴: $(grep 'soak: view' "$OUT/resume-second.log" || echo '기록 없음')"
fi

echo "== e2e_session (로컬 서버와 상대역)"
# 지난번의 코드가 남아 있으면 상대역이 없는 구름으로 들어가려 한다.
rm -f "$OUT/session/code.txt" "$OUT/session/peer-leave.txt"
target/debug/examples/e2e_peer "$SERVER" "$OUT/session" > "$OUT/peer.log" 2>&1 &
run e2e_session env HOME="$(home session)" target/debug/examples/e2e_session "$OUT/session" "$SERVER_PID"
wait 2>/dev/null || true
echo "장면: $OUT"
if [ "$FAILED" -ne 0 ]; then echo "실패한 확인이 있다."; fi
exit "$FAILED"
