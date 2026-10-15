// 개발용 빌드: 실행 중인 Cloudroom을 닫고, 현재 git 해시를 넣어 빌드한 뒤 바로 실행한다.
// 해시는 설정 화면의 버전 위에 보여 준다. (예: a1b2c3d)
// 배포 파일(client-version*.json)은 만들지 않는다. tauri build에 넘길 옵션은 -- 뒤에 적는다.
//   npm run build:dev
//   npm run build:dev -- --bundles app,dmg
import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const clientDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const git = args => spawnSync("git", args, { cwd: clientDir, encoding: "utf8" });

const head = git(["rev-parse", "--short=7", "HEAD"]);
if (head.status !== 0) {
  console.error("git 해시를 읽지 못했습니다. git 저장소 안에서 실행해 주세요.");
  process.exit(1);
}
// 커밋하지 않은 변경이 있으면 -dirty를 붙여 어떤 코드로 만든 빌드인지 구분한다.
const dirty = git(["status", "--porcelain", "--untracked-files=no"]).stdout.trim() !== "";
const hash = `${head.stdout.trim()}${dirty ? "-dirty" : ""}`;
const commitTime = git(["log", "-1", "--format=%ct"]).stdout.trim();
console.log(`build hash: ${hash}`);

// 실행 중이면 빌드 파일이 잠겨 덮어쓸 수 없으므로 먼저 닫는다.
const win = process.platform === "win32";
const targetDir = join(clientDir, "..", "target", "release");
if (win) {
  const killed = spawnSync("taskkill", ["/F", "/IM", "cloudroom.exe"], { encoding: "utf8" });
  if (killed.status === 0) console.log("실행 중인 Cloudroom을 닫았습니다.");
} else {
  const killed = spawnSync("pkill", ["-x", "cloudroom"], { encoding: "utf8" });
  if (killed.status === 0) console.log("실행 중인 Cloudroom을 닫았습니다.");
}

const npx = process.platform === "win32" ? "npx.cmd" : "npx";
const result = spawnSync(npx, ["tauri", "build", ...process.argv.slice(2)], {
  cwd: clientDir,
  stdio: "inherit",
  shell: process.platform === "win32",
  env: { ...process.env, CLOUDROOM_BUILD_HASH: hash, CLOUDROOM_BUILD_COMMIT_TIME: commitTime, CLOUDROOM_BUILD_TIME: String(Math.floor(Date.now() / 1000)) },
});
if (result.status !== 0) process.exit(result.status ?? 1);

// 빌드가 끝나면 방금 만든 앱을 실행한다.
const app = win ? join(targetDir, "cloudroom.exe") : join(targetDir, "bundle", "macos", "Cloudroom.app");
if (!existsSync(app)) {
  console.log(`빌드한 앱을 찾지 못해 실행하지 않았습니다: ${app}`);
  process.exit(0);
}
console.log(`실행: ${app}`);
const launcher = win ? spawn(app, [], { detached: true, stdio: "ignore" }) : spawn("open", [app], { detached: true, stdio: "ignore" });
launcher.unref();
