// macOS 배포 파일 정리. 코드 서명/공증 없이 ad-hoc 서명(tauri.macos.conf.json의 signingIdentity "-")만 합니다.
// client-version.json은 Windows 자동 업데이트(Cloudroom64Setup.exe)용이라 여기서는 건드리지 않습니다.
//
// 유니버설(Intel + Apple Silicon) 빌드가 필요하면:
//   rustup target add x86_64-apple-darwin aarch64-apple-darwin
//   npx tauri build --bundles app,dmg --target universal-apple-darwin && node scripts/make-mac-release.mjs
// 결과물은 target/universal-apple-darwin/release/bundle/dmg에 생기며 이 스크립트가 같이 찾습니다.
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const clientDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outFlag = process.argv.indexOf("--out");
const requestedOut = outFlag > 0 && process.argv[outFlag + 1] ? process.argv[outFlag + 1] : process.env.CLOUDROOM_RELEASE_DIR;
const outDir = resolve(requestedOut || join(clientDir, "release"));

const cargoToml = readFileSync(join(clientDir, "src-tauri", "Cargo.toml"), "utf8");
const version = cargoToml.match(/^\s*version\s*=\s*"([^"]+)"/m)?.[1];
if (!version) {
  console.error("src-tauri/Cargo.toml에서 version을 찾지 못했습니다.");
  process.exit(1);
}

const targetDirs = [join(clientDir, "..", "target"), join(clientDir, "src-tauri", "target")];
const dmgDirs = targetDirs.flatMap(target => [
  join(target, "release", "bundle", "dmg"),
  join(target, "universal-apple-darwin", "release", "bundle", "dmg"),
]);
const dmgFiles = dmgDirs
  .filter(existsSync)
  .flatMap(directory => readdirSync(directory).filter(name => name.toLowerCase().endsWith(".dmg")).map(name => join(directory, name)));
const matching = dmgFiles.filter(file => basename(file).includes(`_${version}_`));
if (matching.length === 0) {
  console.error(`버전 ${version}에 해당하는 dmg 파일을 찾지 못했습니다. (target/release/bundle/dmg)`);
  process.exit(1);
}
const dmg = matching.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];

mkdirSync(outDir, { recursive: true });
const name = "Cloudroom.dmg";
const target = join(outDir, name);
copyFileSync(dmg, target);
const sha256 = createHash("sha256").update(readFileSync(target)).digest("hex");

console.log(`version : ${version}`);
console.log(`source  : ${basename(dmg)}`);
console.log(`dmg     : ${name}`);
console.log(`sha256  : ${sha256}`);
console.log(`output  : ${outDir}`);
