// macOS 배포 파일 정리. 코드 서명/공증 없이 ad-hoc 서명(tauri.macos.conf.json의 signingIdentity "-")만 합니다.
// Cloudroom.dmg(새로 설치용)와 Cloudroom.app.tar.gz(자동 업데이트용), client-version-mac.json(/api/version-mac 응답, 새로 설치용 dmg 경로 포함)을 만듭니다.
//
// 유니버설(Intel + Apple Silicon) 빌드가 필요하면:
//   rustup target add x86_64-apple-darwin aarch64-apple-darwin
//   npx tauri build --bundles app,dmg --target universal-apple-darwin && node scripts/make-mac-release.mjs
// 결과물은 target/universal-apple-darwin/release/bundle/dmg에 생기며 이 스크립트가 같이 찾습니다.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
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

// 같은 빌드에서 나온 .app을 씁니다. 버전이 다르면 업데이트가 끝없이 반복되므로 확인합니다.
const app = join(dirname(dmg), "..", "macos", "Cloudroom.app");
if (!existsSync(app)) {
  console.error(`${app}을 찾지 못했습니다. --bundles app,dmg로 빌드했는지 확인하세요.`);
  process.exit(1);
}
const appVersion = execFileSync("plutil", ["-extract", "CFBundleShortVersionString", "raw", join(app, "Contents", "Info.plist")], { encoding: "utf8" }).trim();
if (appVersion !== version) {
  console.error(`Cloudroom.app 버전(${appVersion})이 Cargo.toml 버전(${version})과 다릅니다.`);
  process.exit(1);
}

mkdirSync(outDir, { recursive: true });
const sha256Of = file => createHash("sha256").update(readFileSync(file)).digest("hex");

const name = "Cloudroom.dmg";
const target = join(outDir, name);
copyFileSync(dmg, target);

const archiveName = "Cloudroom.app.tar.gz";
const archive = join(outDir, archiveName);
execFileSync("tar", ["-czf", archive, "-C", dirname(app), basename(app)], { env: { ...process.env, COPYFILE_DISABLE: "1" } });
const archiveSha256 = sha256Of(archive);
writeFileSync(join(outDir, "client-version-mac.json"), `${JSON.stringify({ version, sha256: archiveSha256, url: `downloads/${archiveName}`, dmg: `downloads/${name}` }, null, 2)}\n`);

console.log(`version : ${version}`);
console.log(`source  : ${basename(dmg)}`);
console.log(`dmg     : ${name} (${sha256Of(target)})`);
console.log(`update  : ${archiveName} (${archiveSha256})`);
console.log(`output  : ${outDir}`);
