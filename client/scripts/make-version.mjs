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

const setupFiles = [
  join(clientDir, "..", "target", "release", "bundle", "nsis"),
  join(clientDir, "src-tauri", "target", "release", "bundle", "nsis"),
]
  .filter(existsSync)
  .flatMap(directory => readdirSync(directory).filter(name => name.toLowerCase().endsWith("-setup.exe")).map(name => join(directory, name)));
const matching = setupFiles.filter(file => basename(file).includes(`_${version}_`));
if (matching.length === 0) {
  console.error(`버전 ${version}에 해당하는 setup 파일을 찾지 못했습니다. (target/release/bundle/nsis)`);
  console.error("tauri.conf.json에 version이 남아 있으면 Cargo.toml 대신 그 값이 파일 이름에 쓰입니다.");
  process.exit(1);
}
const setup = matching.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];

mkdirSync(outDir, { recursive: true });
const name = "Cloudroom64Setup.exe";
const target = join(outDir, name);
copyFileSync(setup, target);
const sha256 = createHash("sha256").update(readFileSync(target)).digest("hex");
writeFileSync(join(outDir, "client-version.json"), `${JSON.stringify({ version, sha256, url: `downloads/${name}` }, null, 2)}\n`);

console.log(`version : ${version}`);
console.log(`setup   : ${name}`);
console.log(`sha256  : ${sha256}`);
console.log(`output  : ${outDir}`);
