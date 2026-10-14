// client-version.json에서 한 플랫폼 항목만 갱신하고 다른 플랫폼 항목은 그대로 둡니다.
// 최상위 version/sha256/url은 Windows용입니다(이미 배포된 Windows 클라이언트가 이 필드를 읽음). macOS는 "macos" 항목을 씁니다.
// 기준은 서버에 지금 올라가 있는 파일(/api/version)입니다. 서버에 닿지 못하면 출력 폴더의 파일을 씁니다.
// 서버 주소는 --server 옵션 또는 CLOUDROOM_SERVER_URL로 바꿀 수 있습니다.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const DEFAULT_SERVER_URL = "https://cr.nanliburusu.com/";

function serverUrl() {
  const flag = process.argv.indexOf("--server");
  const address = (flag > 0 && process.argv[flag + 1]) || process.env.CLOUDROOM_SERVER_URL || DEFAULT_SERVER_URL;
  return new URL("api/version", address.endsWith("/") ? address : `${address}/`);
}

async function serverManifest() {
  const url = serverUrl();
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(10000) });
    if (response.status === 404) {
      console.log(`서버에 client-version.json이 없어 새로 만듭니다. (${url})`);
      return {};
    }
    if (!response.ok) throw new Error(`http_${response.status}`);
    console.log(`서버의 client-version.json을 기준으로 갱신합니다. (${url})`);
    return await response.json();
  } catch (error) {
    console.warn(`경고: 서버의 client-version.json을 받지 못했습니다. (${url}: ${error.message})`);
    return null;
  }
}

function localManifest(path) {
  if (!existsSync(path)) return {};
  try {
    console.warn(`경고: ${path}를 기준으로 갱신합니다. 다른 플랫폼 항목이 서버와 같은지 확인하세요.`);
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    console.error(`${path}를 읽지 못해 새로 만듭니다.`);
    return {};
  }
}

export async function updateManifest(outDir, platform, entry) {
  const path = join(outDir, "client-version.json");
  let manifest = (await serverManifest()) ?? localManifest(path);
  if (platform === "windows") manifest = { ...manifest, ...entry };
  else manifest[platform] = entry;
  writeFileSync(path, `${JSON.stringify(manifest, null, 2)}\n`);
  return path;
}
