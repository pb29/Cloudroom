#!/usr/bin/env node
// Cloudroom 서버 부하 테스트. 가상 클라이언트가 방을 만들고 입력을 보내면서 서버가 입력을 얼마나 빨리, 빠짐없이 전달하는지 잰다.
//
// 사용 예 (저장소 루트에서)
//   node server/tools/load-test.mjs --server target/release/cloudroom-server.exe --rooms 4 --clients 16 --active 4 --rate 5 --duration 20
//   node server/tools/load-test.mjs --url http://127.0.0.1:8080 --rooms 1 --clients 16 --active 16 --rate 10
//
// 옵션
//   --server <exe>    서버 실행 파일. 주면 임시 데이터 폴더와 빈 포트로 직접 띄우고 끝나면 끈다. (서버 CPU와 메모리도 잰다)
//   --url <주소>      이미 떠 있는 서버 주소. --server를 주지 않을 때 쓴다. 기본 http://127.0.0.1:8080
//   --rooms <수>      만들 방 수. 기본 1
//   --clients <수>    방마다 들어갈 가상 사용자 수. 기본 8 (서버 기본 방 한도는 16)
//   --active <수>     방마다 입력을 보낼 사용자 수. 기본 4
//   --rate <회>       입력하는 사용자 한 명이 1초에 보낼 입력 수. 기본 5 (실제 앱은 최대 10)
//   --duration <초>   입력을 보낼 시간. 기본 20
//   --protocol <v1|v2|mixed>  입력 프레임 형식. v2(기본)는 세기 없는 새 형식, v1은 옛 형식, mixed는 사용자를 번갈아 두 형식으로 접속시킨다.
//                     지연은 v1 사용자끼리만 잴 수 있다. (v2 프레임에는 입력을 구분할 번호를 실을 곳이 없다)
//   주의: 서버는 한 사용자가 10초 넘게 1초에 8회 이상 입력하면 입력을 막는다. --rate 8 이상으로 10초가 넘게 재면 막힘 동작도 함께 보인다.
//
// 보고 내용
//   보낸 입력 / 전달받은 입력 / 전달 비율: 보낸 입력 하나가 방의 다른 사용자 수만큼 전달되어야 한다. 전달 한도나 차단에 걸리면 비율이 내려간다.
//   지연: 입력을 보낸 뒤 다른 사용자가 받을 때까지 걸린 시간. 가상 사용자가 모두 이 프로세스 안에 있으므로 같은 시계로 잰다.
//   서버 프로세스: --server로 띄운 경우 테스트 동안 쓴 CPU 시간과 메모리.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const args = Object.fromEntries(process.argv.slice(2).reduce((pairs, token, index, all) => {
  if (token.startsWith("--")) pairs.push([token.slice(2), all[index + 1] && !all[index + 1].startsWith("--") ? all[index + 1] : "true"]);
  return pairs;
}, []));
const number = (name, fallback) => { const value = Number(args[name] ?? fallback); if (!Number.isFinite(value) || value <= 0) { console.error(`--${name}에는 0보다 큰 숫자를 주세요.`); process.exit(2); } return value; };
const rooms = number("rooms", 1);
const clientsPerRoom = number("clients", 8);
const activePerRoom = Math.min(number("active", 4), clientsPerRoom);
const rate = number("rate", 5);
const duration = number("duration", 20);
const protocolOption = args.protocol && args.protocol !== "true" ? args.protocol : "v2";
if (!["v1", "v2", "mixed"].includes(protocolOption)) { console.error("--protocol은 v1, v2, mixed 중 하나여야 합니다."); process.exit(2); }
const KINDS = [16, 40, 41, 42, 43, 0, 44]; // 서버가 아는 입력 종류(키보드 글자·스페이스·마우스 왼쪽)

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const percentile = (sorted, p) => sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * p))] : 0;
const freePort = () => new Promise(resolve => { const probe = createServer(); probe.listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); }); });

// ---- 서버 프로세스 측정 ----
function processStats(pid) {
  if (process.platform === "win32") {
    const run = spawnSync("powershell", ["-NoProfile", "-Command", `$p = Get-Process -Id ${pid}; "$($p.TotalProcessorTime.TotalSeconds) $($p.WorkingSet64)"`], { encoding: "utf8" });
    const [cpu, memory] = (run.stdout || "").trim().split(/\s+/).map(Number);
    return Number.isFinite(cpu) ? { cpu, memory } : null;
  }
  const run = spawnSync("ps", ["-o", "cputime=,rss=", "-p", String(pid)], { encoding: "utf8" });
  const [time, rss] = (run.stdout || "").trim().split(/\s+/);
  if (!time) return null;
  const parts = time.split(":").map(Number);
  return { cpu: parts.reduce((total, part) => total * 60 + part, 0), memory: Number(rss) * 1024 };
}

let serverProcess = null;
let dataDir = null;
let baseUrl = args.url && args.url !== "true" ? args.url : "http://127.0.0.1:8080";
async function startServer(executable) {
  const port = await freePort();
  dataDir = mkdtempSync(join(tmpdir(), "cloudroom-loadtest-"));
  serverProcess = spawn(executable, [], { windowsHide: true, env: { ...process.env, PORT: String(port), CLOUDROOM_DATA: dataDir, CLOUDROOM_TRUST_PROXY: "0", CLOUDROOM_MAX_ROOM_SIZE: String(Math.max(16, clientsPerRoom)) }, stdio: ["ignore", "ignore", "pipe"] });
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("서버가 시작되지 않았습니다.")), 15000);
    serverProcess.stderr.on("data", chunk => { if (chunk.toString().includes("listening")) { clearTimeout(timer); resolve(); } });
    serverProcess.on("exit", code => { clearTimeout(timer); reject(new Error(`서버가 바로 종료되었습니다. (코드 ${code})`)); });
  });
  baseUrl = `http://127.0.0.1:${port}`;
}

// ---- 가상 사용자 ----
const latencies = [];
const sentAt = new Map(); // `${방}:${자리}:${번호}` -> 보낸 시각(ms). 방마다 자리 번호가 겹치므로 방도 키에 넣는다.
let sent = 0;
let received = 0;
let connectFailures = 0;
let badFrames = 0;

function connect(name, room, index) {
  return new Promise((resolve, reject) => {
    const wantCompact = protocolOption === "v2" || (protocolOption === "mixed" && index % 2 === 0);
    const socket = new WebSocket(`${baseUrl.replace(/^http/, "ws").replace(/\/?$/, "/")}ws?nick=${encodeURIComponent(name)}`, wantCompact ? ["cloudroom-v2", "cloudroom-v1"] : "cloudroom-v1");
    socket.binaryType = "arraybuffer";
    const client = { name, room, socket, compact: false, slot: -1, sender: false, seq: 0, timer: null };
    const timer = setTimeout(() => reject(new Error(`${name}: 연결 시간 초과`)), 10000);
    socket.addEventListener("open", () => {
      clearTimeout(timer);
      client.compact = socket.protocol === "cloudroom-v2"; // 서버가 고른 형식을 따른다.
      socket.send(JSON.stringify({ t: "sounds", key: "plastic", mouse: "plastic", pen: "paper", emoji: "1f4a7" }));
      resolve(client);
    });
    socket.addEventListener("error", () => { clearTimeout(timer); reject(new Error(`${name}: 연결 실패`)); });
    socket.addEventListener("message", event => {
      if (typeof event.data === "string") return;
      const bytes = new Uint8Array(event.data);
      const size = client.compact ? 2 : 3; // v2는 [자리, 종류], v1은 [자리, 종류, 세기]
      if (bytes.length % size !== 0) badFrames += 1;
      for (let i = 0; i + size <= bytes.length; i += size) {
        received += 1;
        if (!client.compact) {
          const sentTime = sentAt.get(`${room}:${bytes[i]}:${bytes[i + 2]}`);
          if (sentTime !== undefined) latencies.push(performance.now() - sentTime);
        }
      }
    });
  });
}

// 첫 사용자는 방을 만들고(create), 나머지는 코드로 들어간다(join). 입장 응답(joined)에서 방 코드와 내 자리를 받는다.
function enter(client, request) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${client.name}: 입장 응답 시간 초과`)), 10000);
    const handler = event => {
      if (typeof event.data !== "string") return;
      let message; try { message = JSON.parse(event.data); } catch { return; }
      if (message.t === "error") { clearTimeout(timer); client.socket.removeEventListener("message", handler); reject(new Error(`${client.name}: ${message.message || message.code || "error"}`)); }
      if (message.t === "joined") {
        clearTimeout(timer); client.socket.removeEventListener("message", handler);
        client.slot = message.me; resolve(message.code);
      }
    };
    client.socket.addEventListener("message", handler);
    client.socket.send(JSON.stringify(request));
  });
}

async function setupRoom(roomIndex) {
  const clients = [];
  const first = await connect(`LT-${roomIndex}-0`, roomIndex, 0);
  const code = await enter(first, { t: "create", public: false, chat: false });
  clients.push(first);
  for (let i = 1; i < clientsPerRoom; i++) {
    try {
      const client = await connect(`LT-${roomIndex}-${i}`, roomIndex, i);
      await enter(client, { t: "join", code });
      clients.push(client);
    } catch (error) { connectFailures += 1; console.error(error.message); }
  }
  clients.forEach((client, index) => { client.sender = index < activePerRoom; });
  return clients;
}

function startSending(client) {
  const kind = KINDS[Math.abs(client.slot) % KINDS.length];
  const period = 1000 / rate;
  // 모든 사용자가 같은 순간에 보내지 않도록 시작 시각을 흩뜨린다.
  setTimeout(() => {
    client.timer = setInterval(() => {
      if (client.socket.readyState !== WebSocket.OPEN) return;
      client.seq = (client.seq + 1) & 0xff;
      if (!client.compact) sentAt.set(`${client.room}:${client.slot}:${client.seq}`, performance.now());
      client.socket.send(new Uint8Array(client.compact ? [kind] : [kind, client.seq]));
      sent += 1;
    }, period);
  }, Math.random() * period);
}

async function main() {
  if (args.server && args.server !== "true") await startServer(args.server);
  console.log(`형식 ${protocolOption}  서버 ${baseUrl}  방 ${rooms}개 x 사용자 ${clientsPerRoom}명 (입력 ${activePerRoom}명 x 초당 ${rate}회), ${duration}초`);

  const all = [];
  const setupStart = performance.now();
  for (let r = 0; r < rooms; r++) all.push(...await setupRoom(r));
  console.log(`접속 ${all.length}명 (실패 ${connectFailures}) — ${((performance.now() - setupStart) / 1000).toFixed(1)}초`);
  if (all.length === 0) throw new Error("접속한 사용자가 없습니다.");

  const senders = all.filter(client => client.sender);
  const statsBefore = serverProcess ? processStats(serverProcess.pid) : null;
  const wallStart = performance.now();
  senders.forEach(startSending);

  let lastReceived = 0;
  for (let second = 1; second <= duration; second++) {
    await sleep(1000);
    if (second % 5 === 0 || second === duration) {
      console.log(`  ${String(second).padStart(3)}초  보냄 ${sent}  받음 ${received} (최근 5초 초당 ${Math.round((received - lastReceived) / 5)})`);
      lastReceived = received;
    }
  }
  senders.forEach(client => clearInterval(client.timer));
  await sleep(1000); // 마지막으로 보낸 입력이 도착할 시간
  const wallSeconds = (performance.now() - wallStart) / 1000;
  const statsAfter = serverProcess ? processStats(serverProcess.pid) : null;

  // 보낸 입력 하나는 같은 방의 나머지 사용자 수만큼 전달되어야 한다.
  const expected = sent * (clientsPerRoom - 1);
  const sorted = latencies.slice().sort((a, b) => a - b);
  console.log("\n결과");
  console.log(`  보낸 입력        ${sent}회 (초당 ${(sent / duration).toFixed(1)})`);
  console.log(`  전달받은 입력    ${received}회 (초당 ${(received / duration).toFixed(1)})`);
  console.log(`  전달 비율        ${expected ? ((received / expected) * 100).toFixed(1) : "-"}%  (기대 ${expected}회)`);
  if (badFrames) console.log(`  형식이 맞지 않은 프레임  ${badFrames}개`);
  console.log(`  지연(ms)         p50 ${percentile(sorted, 0.5).toFixed(1)}  p95 ${percentile(sorted, 0.95).toFixed(1)}  p99 ${percentile(sorted, 0.99).toFixed(1)}  최대 ${(sorted[sorted.length - 1] ?? 0).toFixed(1)}`);
  if (statsBefore && statsAfter) {
    console.log(`  서버 CPU         ${(statsAfter.cpu - statsBefore.cpu).toFixed(2)}초 사용 / ${wallSeconds.toFixed(1)}초 (코어 1개 기준 약 ${(((statsAfter.cpu - statsBefore.cpu) / wallSeconds) * 100).toFixed(1)}%)`);
    console.log(`  서버 메모리      ${(statsAfter.memory / 1048576).toFixed(1)}MB`);
  }
  if (received < expected * 0.98) console.log("  ※ 전달 비율이 낮습니다. 서버의 전달 한도(사용자당 초당 10개)나 입력 폭주 차단(10초 넘게 초당 8회 이상)에 걸렸을 수 있습니다.");

  all.forEach(client => client.socket.close());
}

try { await main(); }
catch (error) { console.error(error.message); process.exitCode = 1; }
finally {
  if (serverProcess) serverProcess.kill();
  if (dataDir) { await sleep(300); try { rmSync(dataDir, { recursive: true, force: true }); } catch { /* 서버가 아직 파일을 잡고 있으면 임시 폴더만 남는다 */ } }
}
