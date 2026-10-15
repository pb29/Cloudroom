import { createHash } from "node:crypto";
import { brotliCompressSync, constants as zlibConstants } from "node:zlib";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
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

// 설치 프로그램은 직접 만든 실행 파일(installer 폴더)에 압축한 앱을 붙여서 만든다.
//   [설치 프로그램 본체][압축한 앱][메타 JSON][메타 길이 u32][매직 8바이트]   (installer/src/payload.rs와 같은 구조)
const releaseDirs = [join(clientDir, "..", "target", "release"), join(clientDir, "src-tauri", "target", "release")];
// 설치 프로그램은 앱과 별도의 workspace(installer 폴더)라서 결과물도 installer/target에 있다.
const installerDirs = [join(clientDir, "..", "installer", "target", "release")];
const findIn = (directories, file) => directories.map(directory => join(directory, file)).find(existsSync);
const appExe = findIn(releaseDirs, "cloudroom.exe");
const stubExe = findIn(installerDirs, "cloudroom-installer.exe");
if (!appExe || !stubExe) {
  console.error(`${!appExe ? "cloudroom.exe" : "cloudroom-installer.exe"}를 찾지 못했습니다. (target/release, installer/target/release)`);
  console.error("npm run release가 앱(tauri build --no-bundle)과 설치 프로그램(cargo build --release --manifest-path ../installer/Cargo.toml)을 먼저 빌드합니다.");
  process.exit(1);
}

const app = readFileSync(appExe);
const packed = brotliCompressSync(app, { params: { [zlibConstants.BROTLI_PARAM_QUALITY]: 11, [zlibConstants.BROTLI_PARAM_LGWIN]: 24, [zlibConstants.BROTLI_PARAM_SIZE_HINT]: app.length } });
const meta = Buffer.from(JSON.stringify({ version, raw_len: app.length, sha256: createHash("sha256").update(app).digest("hex"), payload_len: packed.length }));
const length = Buffer.alloc(4);
length.writeUInt32LE(meta.length);
const setupBytes = Buffer.concat([readFileSync(stubExe), packed, meta, length, Buffer.from("CRSETUP1")]);

mkdirSync(outDir, { recursive: true });
const name = "Cloudroom64Setup.exe";
const target = join(outDir, name);
writeFileSync(target, setupBytes);
const sha256 = createHash("sha256").update(setupBytes).digest("hex");
writeFileSync(join(outDir, "client-version.json"), `${JSON.stringify({ version, sha256, url: `downloads/${name}` }, null, 2)}
`);

console.log(`version : ${version}`);
console.log(`setup   : ${name}`);
console.log(`sha256  : ${sha256}`);
console.log(`output  : ${outDir}`);
