import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./style.css";

// Cloudroom is a canvas-like desktop UI; suppress WebView's generic image actions.
document.addEventListener("contextmenu", event => event.preventDefault());

const W = 951;
const H = 692;
const soundAssetUrls = import.meta.glob("../resources/sounds/**/*.wav", { eager: true, query: "?url", import: "default" });
const soundPackManifests = import.meta.glob("../resources/sounds/**/pack.json", { eager: true, import: "default" });

function discoverSoundPacks() {
  const packs = { Key: [], Mouse: [], Pen: [] };
  for (const [manifestPath, metadata] of Object.entries(soundPackManifests)) {
    const normalized = manifestPath.replaceAll("\\", "/");
    const match = normalized.match(/\/sounds\/(Key|Mouse|Pen)\/([^/]+)\/pack\.json$/i);
    if (!match) continue;
    const category = match[1][0].toUpperCase() + match[1].slice(1).toLowerCase();
    const folder = match[2];
    const orderMatch = folder.match(/^(\d+)_/);
    const id = folder.replace(/^\d+_/, "").toLowerCase();
    const packName = metadata?.name;
    const displayName = (typeof packName === "string" ? packName : packName?.ko || packName?.en) || folder.replace(/^\d+_/, "");
    packs[category].push({ id, folder, order: orderMatch ? Number(orderMatch[1]) : Number.MAX_SAFE_INTEGER, displayName });
  }
  for (const category of Object.keys(packs)) {
    packs[category].sort((a, b) => a.order - b.order || a.folder.localeCompare(b.folder));
  }
  return packs;
}

const soundPacks = discoverSoundPacks();
function soundPackHasAudio(category, id) {
  const pack = (soundPacks[category] || []).find(candidate => candidate.id === id);
  if (!pack) return false;
  const directory = `/sounds/${category}/${pack.folder}/`.toLowerCase();
  return Object.keys(soundAssetUrls).some(path => path.replaceAll("\\", "/").toLowerCase().includes(directory));
}
function defaultSoundPack(category) {
  const packs = soundPacks[category] || [];
  const firstWithAudio = packs.find(pack => soundPackHasAudio(category, pack.id));
  return firstWithAudio?.id || packs[0]?.id || "";
}
const initialSettings = {
  serverUrl: "https://cr.nanliburusu.com/", username: null, token: null, isGuest: false,
  nickname: "", volume: 80, speakerDevice: null, speakerDeviceName: null, keyboardVolume: 100,
  mouseVolume: 100, tabletVolume: 100, keyboardSound: defaultSoundPack("Key"), mouseSound: defaultSoundPack("Mouse"), tabletSound: defaultSoundPack("Pen"),
  listenSelf: false, minimizeToTray: true,
  othersUseMySounds: false, spatialAudio: true, channelBalance: 60, logEnabled: false,
  windowWidth: 951, windowHeight: 692,
};
const cloudPath = "M388.527 317.44H101.915C54.679 317.44 16.386 279.073 16.386 231.744c0-42.356 30.678-77.512 70.979-84.436-.747-4.387-1.158-8.888-1.158-13.489 0-44 35.6-79.669 79.513-79.669 14.343 0 27.786 3.824 39.404 10.482C226.646 30.651 264.524 8.095 307.663 8.095c63.092 0 114.932 48.241 120.801 109.916 37.233 15.702 63.375 52.597 63.375 95.613 0 57.208-46.238 103.593-103.312 103.69Z";
const backgroundCanvas = document.createElement("canvas");
backgroundCanvas.id = "sky";
backgroundCanvas.width = W;
backgroundCanvas.height = H;
let settings = { ...initialSettings };
let view = "home";
let settingsOpen = false;
let settingsTab = "sound";
let roomCode = "";
let toastTimer;
let resetDialogOpen = false;
let promptState = null;
let pendingUsername = "";
let pendingPassword = "";
let guestConfirmOpen = false;
let accountDialog = "";
let sessionConnected = false;
let sessionJoined = false;
let sessionAttempting = false;
let sessionAttemptId = 0;
let roomAckTimer;
let sessionMembers = [];
let mySlot = -1;
let sessionIntent = "create";
let lastInputSent = 0;
let globalInputUnlisten = null;
let audioContext = null;
let audioBuffers = new Map();
let audioDevices = [];
let offlineTimer = null;
let updateInfo = null;
let updateStatus = "idle";
let updateProgress = 0;
let appVersion = "0.1.0";
const diagnosticLogTimes = new Map();
const adjectives = "가냘픈,가엾은,거센,거친,게으른,고마운,고운,귀여운,기쁜,난데없는,날랜,날카로운,너그러운,늦은,더운,덜된,동그란,뒤늦은,뛰어난,뜨거운,메스꺼운,무거운,무딘,무른,무서운,미끄러운,미운,바쁜,반가운,밝은,보드라운,부드러운,빠른,뽀얀,뿌연,새로운,서툰,성가신,센,수줍은,쏜살같은,아름다운,아쉬운,아픈,엄청난,여유로운,의심스러운,점잖은,조그만,지혜로운,짓궂은,푸른,한결같은,흐린,희망찬,한가로운".split(",");
const animals = "고양이,강아지,거북이,토끼,뱀,사자,호랑이,표범,치타,하이에나,기린,코끼리,코뿔소,하마,악어,펭귄,부엉이,올빼미,곰,돼지,소,닭,독수리,타조,고릴라,오랑우탄,침팬지,원숭이,코알라,캥거루,고래,상어,칠면조,직박구리,쥐,청설모,메추라기,앵무새,삵,스라소니,판다,오소리,오리,거위,백조,두루미,고슴도치,두더지,아홀로틀,맹꽁이,너구리,개구리,두꺼비,카멜레온,이구아나,노루,제비,까치,고라니,수달,당나귀,순록,염소,공작,바다표범,들소,박쥐,참새,물개,바다사자,살모사,구렁이,얼룩말,산양,멧돼지,카피바라,도롱뇽,북극곰,퓨마,미어캣,코요테,라마,딱따구리,기러기,비둘기,스컹크,돌고래,까마귀,매,낙타,여우,사슴,늑대,재규어,알파카,양,다람쥐,담비".split(",");

function diagnosticLog(message, key = message, intervalMs = 0) {
  if (!settings.logEnabled) return;
  const now = Date.now();
  if (intervalMs && now - (diagnosticLogTimes.get(key) || 0) < intervalMs) return;
  diagnosticLogTimes.set(key, now);
  console.info(`[Cloudroom] ${message}`);
  void invoke("write_diagnostic_log", { message }).catch(error => console.warn("Cloudroom 로그 기록 실패", error));
}

function paintBackgroundOnce() {
  const ctx = backgroundCanvas.getContext("2d", { alpha: false });
  ctx.fillStyle = "#b1dafd";
  ctx.fillRect(0, 0, W, H);
  const path = new Path2D(cloudPath);
  const draw = (x, y, scale, alpha, sigma) => {
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(scale, scale);
    ctx.shadowColor = `rgba(79, 123, 153, ${alpha})`;
    ctx.shadowBlur = sigma * 3;
    ctx.shadowOffsetY = 6;
    ctx.fillStyle = "#f3f9ff";
    ctx.fill(path);
    ctx.shadowColor = "transparent";
    ctx.shadowBlur = 0;
    const shade = ctx.createLinearGradient(0, 8, 0, 318);
    shade.addColorStop(0, "#ffffff");
    shade.addColorStop(1, "#eff8ff");
    ctx.fillStyle = shade;
    ctx.fill(path);
    ctx.restore();
  };
  draw(-66.0667, 130.9, 1, 0.06, 3.742);
  draw(306.33, 295.56, 1.3906, 0.09, 6);
}
paintBackgroundOnce();

function resizeStage() {
  const scale = Math.max(window.innerWidth / W, window.innerHeight / H);
  document.querySelector("#stage")?.style.setProperty("--scale", scale);
}
window.addEventListener("resize", resizeStage);

function render() {
  const app = document.querySelector("#app");
  app.innerHTML = `<div id="stage" style="--scale:1">
    <div class="sky-holder"></div>
    ${view === "prompt" ? promptMarkup() : view === "home" ? homeMarkup() : view === "offline" ? offlineMarkup() : sessionMarkup()}
    ${settingsOpen ? settingsMarkup() : ""}
  </div>
  ${updatePopupMarkup()}
  ${view === "prompt" ? "" : `<button class="droplet" id="options" aria-label="설정"><svg class="droplet-body" viewBox="0 0 36 49" aria-hidden="true"><path d="M18 1C13 10 2 20 2 31a16 16 0 0 0 32 0C34 20 23 10 18 1Z"/></svg>${settingsOpen ? '<svg class="droplet-x" viewBox="0 0 36 49" aria-hidden="true"><path d="M12 25 24 37M24 25 12 37"/></svg>' : ""}</button>`}
  ${resetDialogOpen ? `<div class="modal-backdrop" id="reset-dialog"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="reset-title"><p id="reset-title">소리에서 변경한 값을 초기화 할까요?</p><div><button class="modal-confirm" id="confirm-reset">초기화</button><button class="modal-cancel" id="cancel-reset">취소</button></div></section></div>` : ""}
  ${guestConfirmOpen ? `<div class="modal-backdrop"><section class="modal-card" role="dialog" aria-modal="true"><p>계정 없이도 사용할 수 있지만 일부 기능 사용에 제약이 있을 수 있습니다.</p><div><button class="modal-confirm" id="guest-confirm">확인</button><button class="modal-cancel" id="guest-cancel">취소</button></div></section></div>` : ""}
  ${accountDialog ? `<div class="modal-backdrop"><section class="modal-card" role="dialog" aria-modal="true"><p>${accountDialog === "logout" ? "정말 로그아웃 할까요?" : "별명을 바꾸려면 구름에서 나가야 해요. 나갈까요?"}</p><div><button class="modal-confirm" id="account-confirm">${accountDialog === "logout" ? "로그아웃" : "나가기"}</button><button class="modal-cancel" id="account-cancel">취소</button></div></section></div>` : ""}
  <div id="toast" class="toast" role="status"></div>`;
  const stage = document.querySelector("#stage");
  stage.querySelector(".sky-holder").append(backgroundCanvas);
  resizeStage();
  document.querySelector("#options")?.addEventListener("click", () => { settingsOpen = !settingsOpen; render(); });
  bindUpdatePopup();
  if (view === "prompt") bindPrompt(); else if (view === "home") bindHome(); else if (view === "session") bindSession();
  if (settingsOpen) bindSettings();
}

function homeMarkup() {
  const hour = new Date().getHours();
  const hello = hour >= 5 && hour < 12 ? "좋은 아침이에요" : hour < 18 && hour >= 12 ? "좋은 오후예요" : hour < 22 && hour >= 18 ? "좋은 저녁이에요" : "좋은 밤이에요";
  const nickname = settings.nickname?.trim() || "게스트";
  return `<div class="greeting"><span>${hello}</span><span>${escapeHtml(nickname)} 님!</span></div>
    <button class="create-cloud" id="create-room" aria-label="구름 만들기"><svg viewBox="0 0 496 330" aria-hidden="true"><path d="${cloudPath}"/></svg><span>구름 만들기</span></button>
    <div class="code-entry"><input id="room-code" maxlength="6" autocomplete="off" placeholder="코드 입력" aria-label="코드 입력"><button id="join-room" class="enter-button" aria-label="참가"><svg viewBox="0 0 44 44" aria-hidden="true"><path d="M10 22h23M23 11l11 11-11 11"/></svg></button></div>`;
}

function offlineMarkup() {
  return `<div class="offline-message" role="status">서버에 연결할 수 없어요.</div>`;
}

function promptMarkup() {
  const p = promptState;
  return `<section class="setup-screen" aria-label="Cloudroom 설정">
    <div class="setup-card">
      ${p.heading ? `<h1>${escapeHtml(p.heading)}</h1>` : ""}
      ${p.label ? `<label for="setup-input">${escapeHtml(p.label)}</label>` : ""}
      <div class="setup-input-wrap"><input id="setup-input" type="${p.password ? "password" : "text"}" maxlength="${p.maxLength}" value="${escapeHtml(p.value)}" placeholder="${escapeHtml(p.placeholder)}" autocomplete="${p.password ? "new-password" : "off"}">${p.password ? `<button type="button" id="setup-eye" class="setup-eye" aria-label="비밀번호 보기"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/><path class="slash" d="M4 4l16 16"/></svg></button>` : ""}<button id="setup-submit" aria-label="다음" class="setup-submit ${p.valid ? "active" : ""}"><svg viewBox="0 0 44 44" aria-hidden="true"><path d="M10 22h23M23 11l11 11-11 11"/></svg></button></div>
      <p class="setup-hint ${p.error ? "error" : ""}">${escapeHtml(p.error || p.hint)}</p>
      ${p.extra || p.cancelable ? `<div class="setup-actions">${p.cancelable ? '<button class="setup-extra" id="setup-back">← 돌아가기</button>' : ""}${p.extra ? `<button class="setup-extra" id="setup-extra">${escapeHtml(p.extra)}</button>` : ""}</div>` : ""}
      ${p.link ? `<button class="setup-link" id="setup-link">${escapeHtml(p.link)}</button>` : ""}
    </div>
  </section>`;
}

const promptDefinitions = {
  username: { heading: "", label: "사용자명", placeholder: "사용자명 입력", hint: "3~32자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.", maxLength: 32, link: "계정을 만들고 싶지 않아요." },
  password: { heading: "계정 생성", label: "비밀번호", placeholder: "비밀번호 입력", hint: "8자 이상 입력해주세요. 다른 사이트에서 사용하지 않는 비밀번호를 사용해주세요.", maxLength: 128, password: true, link: "← 사용자명 다시 입력" },
  passwordConfirm: { heading: "비밀번호 확인", label: "비밀번호", placeholder: "비밀번호 재입력", hint: "입력한 비밀번호를 한 번 더 입력해주세요.", maxLength: 128, password: true, link: "← 처음부터 다시" },
  login: { heading: "로그인", label: "비밀번호", placeholder: "비밀번호 입력", hint: "계정 비밀번호를 입력해주세요.", maxLength: 128, password: true, link: "← 사용자명 다시 입력" },
  nickname: { heading: "별명 설정", label: "별명", placeholder: "별명 입력", hint: "별명은 중복 설정 가능합니다.", maxLength: 512, extra: "무작위 설정" },
};

function showPrompt(step, value = "", error = "", cancelable = false) {
  const def = promptDefinitions[step];
  settingsOpen = false;
  promptState = { step, ...def, value, error, cancelable, valid: promptValid(step, value) };
  view = "prompt";
  render();
  document.querySelector("#setup-input")?.focus();
}

function promptValid(step, value) {
  if (step === "username") return /^[a-z0-9_.]{3,32}$/.test(value);
  if (step === "password") return value.length >= 8 && value.length <= 128;
  if (step === "passwordConfirm" || step === "login") return value.length > 0 && value.length <= 128;
  if (step === "nickname") return value.trim().length > 0 && Array.from(value.trim()).length <= 128 && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);
  return false;
}

async function callApi(method, path, body = null, token = settings.token) {
  return invoke("api_request", { serverUrl: settings.serverUrl, method, path, token, body });
}

function updatePrompt() {
  const input = document.querySelector("#setup-input");
  if (!input) return;
  const p = promptState;
  if (p.step === "username") input.value = input.value.toLowerCase();
  p.value = input.value;
  p.valid = promptValid(p.step, p.value);
  p.error = "";
  document.querySelector("#setup-submit").classList.toggle("active", p.valid);
  const hint = document.querySelector(".setup-hint");
  if (p.step === "nickname" && Array.from(p.value.trim()).length >= 128) hint.textContent = "별명은 최대 128자까지 설정할 수 있습니다.";
  else hint.textContent = p.hint;
}

function bindPrompt() {
  const input = document.querySelector("#setup-input");
  input.addEventListener("input", updatePrompt);
  input.addEventListener("keydown", event => { if (event.key === "Enter" && promptValid(promptState.step, input.value)) submitPrompt(); });
  document.querySelector("#setup-submit").addEventListener("click", submitPrompt);
  document.querySelector("#setup-eye")?.addEventListener("click", event => {
    const shown = input.type === "password";
    input.type = shown ? "text" : "password";
    event.currentTarget.classList.toggle("shown", shown);
    input.focus();
  });
  document.querySelector("#setup-back")?.addEventListener("click", () => { view = "home"; render(); });
  document.querySelector("#setup-extra")?.addEventListener("click", () => {
    let nickname;
    do { nickname = `${adjectives[Math.floor(Math.random()*adjectives.length)]} ${animals[Math.floor(Math.random()*animals.length)]}`; } while (nickname === input.value && adjectives.length * animals.length > 1);
    input.value = nickname; updatePrompt(); input.focus();
  });
  document.querySelector("#setup-link")?.addEventListener("click", () => {
    if (promptState.step === "username") { guestConfirmOpen = true; render(); }
    else showPrompt("username");
  });
  document.querySelector("#guest-confirm")?.addEventListener("click", () => {
    guestConfirmOpen = false; settings.username = null; settings.token = null; settings.isGuest = true; showPrompt("nickname");
  });
  document.querySelector("#guest-cancel")?.addEventListener("click", () => { guestConfirmOpen = false; render(); });
}

async function submitPrompt() {
  const input = document.querySelector("#setup-input");
  const value = input.value;
  if (!promptValid(promptState.step, value)) return;
  const step = promptState.step;
  const submit = document.querySelector("#setup-submit");
  submit.disabled = true;
  try {
    if (step === "username") {
      const result = await callApi("GET", `api/username?name=${encodeURIComponent(value)}`, null, null);
      if (!result.valid) throw new Error("사용자명 형식이 올바르지 않습니다.");
      pendingUsername = value;
      showPrompt(result.available ? "password" : "login");
    } else if (step === "password") {
      pendingPassword = value; showPrompt("passwordConfirm");
    } else if (step === "passwordConfirm") {
      if (value !== pendingPassword) throw new Error("비밀번호가 일치하지 않아요.");
      const auth = await callApi("POST", "api/register", { username: pendingUsername, password: value }, null);
      settings.username = auth.username; settings.token = auth.token; settings.isGuest = false; settings.nickname = auth.nickname || ""; pendingPassword = "";
      if (settings.nickname) await openHome(); else showPrompt("nickname");
    } else if (step === "login") {
      const auth = await callApi("POST", "api/login", { username: pendingUsername, password: value }, null);
      settings.username = auth.username; settings.token = auth.token; settings.isGuest = false; settings.nickname = auth.nickname || "";
      if (settings.nickname) await openHome(); else showPrompt("nickname");
    } else if (step === "nickname") {
      const nickname = value.trim();
      if (settings.token) {
        try { await callApi("PUT", "api/nickname", { nickname }); }
        catch (error) { if (!String(error).includes("404") && !String(error).includes("405")) throw error; }
      }
      settings.nickname = nickname; await persist(); view = "home"; render();
    }
    await persist();
  } catch (error) {
    const code = String(error?.message || error);
    const messages = { username_taken: "이미 사용 중인 사용자명입니다.", invalid_username: "사용자명 형식이 올바르지 않습니다.", invalid_password: "비밀번호는 8자 이상이어야 합니다.", invalid_credentials: "사용자명 또는 비밀번호가 올바르지 않습니다.", rate_limited: "요청이 너무 많습니다. 잠시 후 다시 시도해주세요.", unauthorized: "로그인이 만료되었어요. 다시 로그인해주세요." };
    promptState.error = messages[code] || code || "요청을 처리하지 못했습니다.";
    promptState.value = value; render(); document.querySelector("#setup-input")?.focus();
  } finally {
    document.querySelector("#setup-submit")?.removeAttribute("disabled");
  }
}

async function openHome() {
  await persist(); view = "home"; render();
}

function sessionMarkup() {
  return `<h1 class="session-title">${escapeHtml(settings.nickname || "게스트")}님의 구름</h1>
    <div class="session-code"><span>구름 코드</span><button id="copy-code" title="클릭해 코드 복사">${escapeHtml(roomCode)}</button></div>
    <div class="members">${sessionMembers.map(member => `<div><span class="person"><i></i><b></b></span><span>${escapeHtml(member.nick || "게스트")}</span>${member.slot === mySlot ? "<small>나</small>" : ""}</div>`).join("")}</div>
    <button class="leave-cloud" id="leave-room">나가기</button>`;
}

function settingsMarkup() {
  const tabs = [["sound", "소리", 309.5], ["display", "디스플레이", 355.5], ["system", "시스템", 401.5], ["account", "계정", 447.5]];
  return `<div class="settings-overlay" id="settings-overlay">
    <svg class="settings-cloud" viewBox="0 0 496 330" preserveAspectRatio="none" aria-hidden="true"><path d="${cloudPath}" transform="translate(496 0) scale(-1 1)"/></svg>
    <nav class="settings-tabs">${tabs.map(([id, name, y]) => `<button data-tab="${id}" class="${settingsTab === id ? "active" : ""}" style="top:${y}px">${name}</button>`).join("")}</nav>
    <div class="settings-content"><div class="settings-inner">${settingsContent()}</div></div>
    <div class="settings-fades" aria-hidden="true"><i class="fade-top"></i><i class="fade-bottom"></i></div>
    <div class="settings-scrollbar" id="settings-scrollbar" aria-hidden="true"><div class="settings-scroll-thumb"></div></div>
    <span class="version">v ${escapeHtml(appVersion)}</span>
  </div>`;
}

function settingsContent() {
  if (settingsTab === "display") return `<h2 class="heading" style="top:25px">일반</h2><p class="display-note">추후 업데이트 예정입니다.</p>`;
  if (settingsTab === "system") return `<h2 class="heading" style="top:25px">일반</h2><label class="toggle-row system-row"><span>Cloudroom 시스템 트레이에 최소화</span><input data-pref="minimizeToTray" type="checkbox" ${settings.minimizeToTray ? "checked" : ""}></label>
    <h2 class="heading" style="top:133px">고급</h2>
    <label class="toggle-row" style="top:175px"><span>로그 기록</span><input data-pref="logEnabled" type="checkbox" ${settings.logEnabled ? "checked" : ""}></label>
    ${settings.logEnabled ? '<button class="open-logs" id="open-logs">로그 폴더 열기</button>' : ""}`;
  if (settingsTab === "account") return `<h2 class="heading" style="top:25px">일반</h2><div class="account-buttons"><button id="change-nickname">별명 바꾸기</button><button id="logout">로그아웃</button></div>`;
  const labels = [["스피커 음량", "volume", 85, 113, 98], ["키보드 음량", "keyboardVolume", 227, 256, 239.5], ["마우스 음량", "mouseVolume", 296, 325, 309], ["타블렛 음량", "tabletVolume", 365, 394, 379]];
  return `<h2 class="heading" style="top:25px">스피커</h2>
    ${labels.map(([name,key,labelY,sliderY,fieldY],i)=>volumeMarkup(name,key,labelY,sliderY,fieldY,i)).join("")}
    <h2 class="heading" style="top:167px">장치</h2>
    <label class="toggle-row" style="top:424px"><span>내 입력 소리 듣기</span><input data-pref="listenSelf" type="checkbox" ${settings.listenSelf ? "checked" : ""}></label>
    <label class="toggle-row" style="top:476px"><span>타인의 소리를 내가 선택한 소리로 듣기</span><input data-pref="othersUseMySounds" type="checkbox" ${settings.othersUseMySounds ? "checked" : ""}></label>
    <h2 class="heading" style="top:535px">효과</h2>
    <label class="toggle-row" style="top:581px"><span>공간 음향</span><input data-pref="spatialAudio" type="checkbox" ${settings.spatialAudio ? "checked" : ""}></label>
    <div class="balance-title"><span>채널 밸런스</span><b>${settings.channelBalance === 50 ? "사용 안 함" : `${100-settings.channelBalance}:${settings.channelBalance}`}</b></div>
    <div class="balance-control"><span class="person marked"><i></i><b></b><em>나</em></span><div class="balance-slider" style="--ratio:${(settings.channelBalance-50)/40}"><span class="balance-rail"><i></i></span><input data-pref="channelBalance" type="range" min="50" max="90" value="${settings.channelBalance}"></div><span class="person thumb-person"><i></i><b></b></span></div>
    <button class="reset-sound" id="reset-sound">설정 초기화</button>`;
}

function volumeMarkup(label, key, yLabel, ySlider, yField, index) {
  const deviceKey = index === 0 ? "speakerDevice" : ["", "keyboardSound", "mouseSound", "tabletSound"][index];
  const soundCategory = [null, "Key", "Mouse", "Pen"][index];
  const choices = index === 0
    ? [["", "Windows 기본 설정"], ...audioDevices.map(device => [device.deviceId, device.label])]
    : (soundPacks[soundCategory] || []).filter(pack => soundPackHasAudio(soundCategory, pack.id)).map(pack => [pack.id, pack.displayName]);
  const selected = index === 0 ? (settings.speakerDevice || "") : (settings[deviceKey] || choices[0][0]);
  return `<div class="volume-label" style="top:${yLabel-13}px">${label}</div>
    <input class="volume-slider" data-pref="${key}" style="top:${ySlider-7}px;--percent:${settings[key]}%" type="range" min="0" max="100" value="${settings[key]}" aria-label="${label}">
    <output class="volume-tooltip" data-volume-for="${key}">${settings[key]}%</output>
    <div class="dropdown" data-dd="${deviceKey}" style="top:${yField-19}px">
      <button type="button" class="dd-button" aria-haspopup="listbox" aria-label="${label} 선택"><span>${escapeHtml((choices.find(([id]) => id === selected) || choices[0] || ["", ""])[1])}</span></button>
      <ul class="dd-list" role="listbox">${choices.map(([id,name]) => `<li role="option" data-value="${escapeHtml(id)}" class="${id === selected ? "selected" : ""}">${escapeHtml(name)}</li>`).join("")}</ul>
    </div>`;
}

function showToast(message, actionLabel, action, duration = 5000) {
  const toast = document.querySelector("#toast");
  if (!toast) return;
  toast.replaceChildren(document.createTextNode(message));
  if (actionLabel && action) {
    const button = document.createElement("button");
    button.className = "toast-action";
    button.textContent = actionLabel;
    button.addEventListener("click", action, { once: true });
    toast.append(button);
  }
  toast.classList.add("visible");
  clearTimeout(toastTimer);
  if (duration > 0) toastTimer = setTimeout(() => toast.classList.remove("visible"), duration);
}

function positionVolumeTooltip(slider, tooltip) {
  const min = Number(slider.min) || 0;
  const max = Number(slider.max) || 100;
  const progress = (Number(slider.value) - min) / Math.max(1, max - min);
  const thumbSize = 21;
  tooltip.style.left = `${slider.offsetLeft + thumbSize / 2 + progress * (slider.clientWidth - thumbSize)}px`;
  tooltip.style.top = `${slider.offsetTop - tooltip.offsetHeight - 7}px`;
}

function bindHome() {
  document.querySelector("#create-room").addEventListener("click", () => { sessionIntent = "create"; void unlockAudio(); void connectSession(); });
  document.querySelector("#join-room").addEventListener("click", () => {
    const code = document.querySelector("#room-code").value.trim().toUpperCase();
    if (code.length !== 6) { showToast("구름 코드를 6자리로 입력해 주세요."); return; }
    sessionIntent = "join"; roomCode = code; void unlockAudio(); void connectSession();
  });
  document.querySelector("#room-code").addEventListener("keydown", e => { if (e.key === "Enter") document.querySelector("#join-room").click(); });
}

function bindSession() {
  document.querySelector("#leave-room").addEventListener("click", leaveSession);
  document.querySelector("#copy-code").addEventListener("click", async () => { await navigator.clipboard.writeText(roomCode); showToast("구름 코드를 복사했어요."); });
}

async function connectSession() {
  const attemptId = ++sessionAttemptId;
  sessionConnected = false; sessionJoined = false; sessionAttempting = true;
  showToast("구름 서버에 연결 중...", null, null, 0);
  try {
    const initialMessage = await invoke("connect_session", {
      serverUrl: settings.serverUrl, nickname: settings.nickname || "게스트", token: settings.token,
      keySound: settings.keyboardSound, mouseSound: settings.mouseSound, penSound: settings.tabletSound,
      create: sessionIntent === "create", code: sessionIntent === "join" ? roomCode : null,
    });
    if (attemptId === sessionAttemptId) {
      sessionAttempting = false; sessionConnected = true;
      if (initialMessage) handleSessionMessage(initialMessage);
      if (attemptId !== sessionAttemptId) return;
      if (!sessionJoined) {
        showToast("구름 생성 응답을 기다리는 중...", null, null, 0);
        clearTimeout(roomAckTimer);
        roomAckTimer = setTimeout(() => {
          if (attemptId !== sessionAttemptId || sessionJoined) return;
          leaveSession();
          showToast("서버가 구름 생성 응답을 보내지 않았습니다.");
        }, 15000);
      }
    }
  } catch (error) {
    if (attemptId !== sessionAttemptId) return;
    sessionAttempting = false;
    console.error("Cloudroom WebSocket 연결 오류", error);
    const reason = String(error?.message || error);
    showToast(reason.includes("websocket_http_401") ? "로그인 인증이 만료되어 구름에 연결할 수 없습니다." : `서버에 연결하지 못했습니다. (${reason})`);
  }
}

function handleSessionMessage(raw) {
  let message; try { message = JSON.parse(raw); } catch { return; }
  if (message.t === "joined") {
    clearTimeout(roomAckTimer);
    sessionJoined = true; roomCode = message.code || roomCode; mySlot = message.me ?? -1; sessionMembers = message.members || [];
    view = "session"; render();
  } else if (message.t === "members") { sessionMembers = message.members || []; if (view === "session") render(); }
  else if (message.t === "left") { void invoke("disconnect_session"); sessionConnected = false; sessionJoined = false; view = "home"; sessionMembers = []; render(); }
  else if (message.t === "error") {
    clearTimeout(roomAckTimer);
    const messageText = ({ not_found: "구름을 찾지 못했습니다.", room_full: "구름이 가득 찼습니다.", already_in_room: "이미 구름에 참가 중입니다.", server_full: "서버가 가득 찼습니다." })[message.error] || "참가하지 못했습니다.";
    leaveSession();
    showToast(messageText);
  }
}

function handleSessionClosed(reason) {
  if (!sessionConnected && !sessionJoined && !sessionAttempting) return;
  clearTimeout(roomAckTimer);
  const wasJoined = sessionJoined;
  sessionAttempting = false; sessionAttemptId++; sessionConnected = false; sessionJoined = false; sessionMembers = []; mySlot = -1;
  if (view === "session") { view = "home"; render(); }
  showToast(wasJoined ? "서버 연결이 종료되었습니다." : `구름 서버 연결 실패: ${String(reason || "연결이 종료되었습니다.")}`);
}

function leaveSession() {
  clearTimeout(roomAckTimer);
  sessionAttempting = false; sessionAttemptId++;
  void invoke("disconnect_session").catch(() => {});
  sessionConnected = false; sessionJoined = false; sessionMembers = []; mySlot = -1; view = "home"; render();
}

function receiveSoundEvents(data) {
  const bytes = new Uint8Array(data);
  for (let i = 0; i + 2 < bytes.length; i += 3) {
    if (bytes[i] === mySlot && !settings.listenSelf) continue;
    playSound(bytes[i] === mySlot ? "local" : bytes[i], bytes[i + 1], bytes[i + 2]);
  }
}

function soundKindName(kind) {
  return kind === 49 ? "alpha_fallback" : ({ 0:"left",1:"middle",2:"wheel",3:"right",4:"side_back",5:"side_forward",8:"left_release",9:"middle_release",10:"right_release",11:"left_hold",12:"middle_hold",13:"right_hold",16:"key_normal",17:"mod_tab",18:"mod_caps",19:"mod_shift_hold",20:"mod_ctrl_hold",21:"mod_alt_hold",22:"mod_enter",23:"mod_escape",32:"pen_tap",33:"pen_stroke",40:"alpha_R1",41:"alpha_R2",42:"alpha_R3",43:"alpha_R4",44:"mod_space",45:"mod_backspace",46:"mod_shift_release",47:"mod_ctrl_release",48:"mod_alt_release" })[kind];
}

function playSound(slot, kind, velocity) {
  let name = soundKindName(kind); if (!name) return;
  const local = slot === "local";
  const category = name === "alpha_fallback" || (kind >= 40 && kind <= 49) ? "Key" : kind < 16 ? "Mouse" : kind < 32 ? "Key" : "Pen";
  const pack = local || settings.othersUseMySounds
    ? (category === "Mouse" ? settings.mouseSound : category === "Key" ? settings.keyboardSound : settings.tabletSound)
    : (sessionMembers.find(member => member.slot === slot)?.[category === "Mouse" ? "mouse" : category === "Key" ? "key" : "pen"] || defaultSoundPack(category));
  const packInfo = (soundPacks[category] || []).find(candidate => candidate.id === pack);
  const packId = packInfo?.id || pack;
  const folder = category;
  const fullStem = `${packId}_${name}`.toLowerCase();
  const expectedDirectory = packInfo ? `/sounds/${folder}/${packInfo.folder}/`.toLowerCase() : `/sounds/${folder}/__missing_pack__/`;
  const dirFiles = Object.entries(soundAssetUrls).filter(([path]) => path.replaceAll("\\", "/").toLowerCase().includes(expectedDirectory));
  const matchesStem = stem => {
    const normalizedStem = stem.toLowerCase();
    return dirFiles.filter(([path]) => {
    const filename = path.toLowerCase().split("/").pop();
    return filename === `${normalizedStem}.wav` || new RegExp(`^${normalizedStem}_\\d+\\.wav$`).test(filename);
    });
  };
  let match = name === "alpha_fallback" ? [] : matchesStem(fullStem);
  if (!match.length && name === "mod_escape") match = matchesStem(`${pack}_mod_esc`);
  if (name.endsWith("_hold") || name.endsWith("_release")) {
    const baseName = name.replace(/_(hold|release)$/, "");
    const hasHoldSound = matchesStem(`${packId}_${baseName}_hold`).length > 0;
    const hasReleaseSound = matchesStem(`${packId}_${baseName}_release`).length > 0;
    if (!hasHoldSound || !hasReleaseSound) {
      if (name.endsWith("_release")) return;
      match = matchesStem(`${packId}_${baseName}`);
      if (match.length) diagnosticLog(`hold/release pair incomplete; using base sound: ${name} -> ${baseName}`, `sound-fallback-${name}`, 1000);
    }
  }
  if (!match.length && (name === "alpha_fallback" || /^alpha_R[1-4]$/.test(name))) {
    const rows = ["alpha_R1", "alpha_R2", "alpha_R3"].sort(() => Math.random() - 0.5);
    if (name !== "alpha_fallback") rows.splice(rows.indexOf(name), 1);
    for (const row of rows) {
      match = matchesStem(`${pack}_${row}`);
      if (match.length) { diagnosticLog(`alpha sound fallback: ${name} -> ${row}`, `alpha-fallback-${name}`, 1000); name = row; break; }
    }
  }
  if (!match.length) {
    diagnosticLog(`sound missing: category=${category}, pack=${pack}, kind=${name}, directory=${expectedDirectory}`, `sound-missing-${category}-${name}`, 2000);
    return;
  }
  const variants = match.sort(([a], [b]) => a.localeCompare(b));
  const url = variants[Math.floor(Math.random() * variants.length)][1];
  const assetLabel = url.startsWith("data:") ? "embedded-audio" : url;
  diagnosticLog(`sound requested: kind=${name}, pack=${pack}, file=${assetLabel}, context=${audioContext?.state || "not-created"}`, `sound-request-${name}`, 100);
  if (!audioContext) {
    try { audioContext = new AudioContext(); }
    catch (error) { diagnosticLog(`AudioContext creation failed: ${String(error)}`, "audio-context-create"); return; }
  }
  if (audioContext.state === "suspended") audioContext.resume().catch(error => diagnosticLog(`AudioContext resume failed: ${String(error)}`, "audio-context-resume"));
  let pending = audioBuffers.get(url);
  if (!pending) {
    pending = fetch(url).then(response => response.arrayBuffer()).then(bytes => audioContext.decodeAudioData(bytes));
    audioBuffers.set(url, pending);
  }
  pending.then(buffer => {
    const source = audioContext.createBufferSource(); source.buffer = buffer;
    const gain = audioContext.createGain();
    const deviceVolume = category === "Key" ? settings.keyboardVolume : category === "Mouse" ? settings.mouseVolume : settings.tabletVolume;
    gain.gain.value = Math.max(0, Math.min(1, settings.volume / 100 * deviceVolume / 100 * (velocity / 255)));
    source.connect(gain); gain.connect(audioContext.destination); source.start();
    diagnosticLog(`sound playback started: kind=${name}, gain=${gain.gain.value.toFixed(3)}`, `sound-start-${name}`, 100);
  }).catch(error => {
    console.error("소리 파일을 재생하지 못했습니다.", url, error);
    diagnosticLog(`sound playback failed: file=${url}; error=${String(error)}`, `sound-error-${name}`);
  });
}

async function installGlobalInputListener() {
  if (globalInputUnlisten) return;
  try {
    diagnosticLog("installing frontend global-input listener");
    globalInputUnlisten = await listen("global-input", event => {
      const { kind, velocity } = event.payload || {};
      if (!Number.isInteger(kind)) return;
      diagnosticLog(`frontend received global input: kind=${kind}; listenSelf=${settings.listenSelf}; sessionConnected=${sessionConnected}; focused=${document.hasFocus()}; visibility=${document.visibilityState}`, `frontend-input-${kind}`, 100);
      if (settings.listenSelf) playSound("local", kind, velocity || 255);
      if (!sessionConnected) return;
      const now = Date.now(); if (now - lastInputSent < 100) return;
      lastInputSent = now;
      void invoke("send_session_binary", { data: [kind, velocity || 255] }).catch(error => console.error(error));
    });
    await listen("global-input-error", event => {
      diagnosticLog(`global input hook error: ${String(event.payload || "unknown")}`);
      showToast(`전역 입력 감지를 시작하지 못했습니다. ${String(event.payload || "")}`);
    });
    await listen("session-message", event => handleSessionMessage(event.payload?.text || ""));
    await listen("session-binary", event => receiveSoundEvents(event.payload || []));
    await listen("session-closed", event => handleSessionClosed(event.payload));
    diagnosticLog("frontend input and session event listeners installed");
  } catch (error) {
    console.error("전역 입력 감지 연결 실패", error);
    diagnosticLog(`frontend event listener installation failed: ${String(error)}`);
  }
}

function bindSettings() {
  const content = document.querySelector(".settings-content");
  const scrollbar = document.querySelector("#settings-scrollbar");
  const thumb = scrollbar.querySelector(".settings-scroll-thumb");
  const fades = document.querySelector(".settings-fades");
  let hideTimer;
  let dragStart = null;
  const updateThumb = () => {
    const maxScroll = Math.max(0, content.scrollHeight - content.clientHeight);
    scrollbar.classList.toggle("no-overflow", maxScroll === 0);
    fades.classList.toggle("has-top-overflow", content.scrollTop > 1);
    fades.classList.toggle("has-bottom-overflow", content.scrollTop < maxScroll - 1);
    const thumbHeight = Math.max(28, scrollbar.clientHeight * content.clientHeight / Math.max(content.scrollHeight, 1));
    const travel = scrollbar.clientHeight - thumbHeight;
    const top = maxScroll === 0 ? 0 : travel * content.scrollTop / maxScroll;
    thumb.style.height = `${thumbHeight}px`;
    thumb.style.transform = `translateY(${top}px)`;
  };
  const updateBalanceState = () => {
    const enabled = settings.spatialAudio;
    document.querySelector(".balance-title")?.classList.toggle("disabled", !enabled);
    document.querySelector(".balance-control")?.classList.toggle("disabled", !enabled);
    const slider = document.querySelector('[data-pref="channelBalance"]');
    if (slider) slider.disabled = !enabled;
  };
  const revealScrollbar = () => {
    scrollbar.classList.add("shown");
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (!scrollbar.matches(":hover")) scrollbar.classList.remove("shown");
    }, 2000);
  };
  const hideAfterPause = () => {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => scrollbar.classList.remove("shown"), 2000);
  };
  content.addEventListener("scroll", () => { updateThumb(); revealScrollbar(); }, { passive: true });
  scrollbar.addEventListener("mouseenter", () => { scrollbar.classList.add("shown"); clearTimeout(hideTimer); });
  scrollbar.addEventListener("mouseleave", hideAfterPause);
  scrollbar.addEventListener("pointerdown", event => {
    if (event.target === thumb) {
      dragStart = { y: event.clientY, scrollTop: content.scrollTop };
      thumb.setPointerCapture(event.pointerId);
    } else {
      const bounds = scrollbar.getBoundingClientRect();
      const thumbHeight = thumb.getBoundingClientRect().height;
      const ratio = Math.max(0, Math.min(1, (event.clientY - bounds.top - thumbHeight / 2) / (bounds.height - thumbHeight)));
      content.scrollTop = ratio * (content.scrollHeight - content.clientHeight);
    }
    revealScrollbar();
  });
  thumb.addEventListener("pointermove", event => {
    if (!dragStart) return;
    const travel = scrollbar.clientHeight - thumb.offsetHeight;
    const scrollable = content.scrollHeight - content.clientHeight;
    content.scrollTop = dragStart.scrollTop + (event.clientY - dragStart.y) * scrollable / Math.max(travel, 1);
  });
  thumb.addEventListener("pointerup", () => { dragStart = null; hideAfterPause(); });
  updateThumb();
  updateBalanceState();
  document.querySelectorAll("[data-tab]").forEach(button => button.addEventListener("click", () => { settingsTab = button.dataset.tab; render(); }));
  document.querySelectorAll("[data-pref]").forEach(input => input.addEventListener("input", () => {
    settings[input.dataset.pref] = input.type === "checkbox" ? input.checked : input.type === "range" ? Number(input.value) : input.value;
    if (input.dataset.pref === "channelBalance") {
      document.querySelector(".balance-title b").textContent = settings.channelBalance === 50 ? "사용 안 함" : `${100-settings.channelBalance}:${settings.channelBalance}`;
      input.closest(".balance-slider")?.style.setProperty("--ratio", String((settings.channelBalance-50)/40));
    }
    if (input.dataset.pref === "spatialAudio") updateBalanceState();
    if (input.type === "range" && input.dataset.pref !== "channelBalance") input.style.setProperty("--percent", `${input.value}%`);
    const output = document.querySelector(`[data-volume-for="${input.dataset.pref}"]`);
    if (output) { output.textContent = `${input.value}%`; positionVolumeTooltip(input, output); }
  }));
  document.querySelectorAll("[data-pref]").forEach(input => input.addEventListener("change", async () => {
    if (input.dataset.pref === "listenSelf") {
      diagnosticLog(`listen-self preference changed: ${input.checked}`);
      if (input.checked) await unlockAudio();
    }
    await persist();
    if (input.dataset.pref === "logEnabled") {
      try { await invoke("set_logging", { enabled: settings.logEnabled }); } catch (error) { console.error(error); }
      diagnosticLog("logging enabled");
      render();
    }
    if (input.dataset.pref === "minimizeToTray") {
      try { await invoke("set_minimize_to_tray", { enabled: settings.minimizeToTray }); } catch (error) { console.error(error); }
    }
  }));
  bindDropdowns(content);
  document.querySelectorAll(".volume-slider").forEach(slider => {
    const tooltip = document.querySelector(`[data-volume-for="${slider.dataset.pref}"]`);
    slider.addEventListener("mouseenter", () => positionVolumeTooltip(slider, tooltip));
    slider.addEventListener("focus", () => positionVolumeTooltip(slider, tooltip));
  });
  document.querySelector("#settings-overlay").addEventListener("click", e => { if (e.target.id === "settings-overlay") { settingsOpen = false; render(); } });
  document.querySelector("#open-logs")?.addEventListener("click", async () => {
    try { await invoke("open_log_folder"); } catch (error) { showToast(`로그 폴더를 열지 못했습니다. (${String(error?.message || error)})`); }
  });
  document.querySelector("#reset-sound")?.addEventListener("click", () => { resetDialogOpen = true; render(); });
  document.querySelector("#confirm-reset")?.addEventListener("click", () => {
    Object.assign(settings, { volume: 80, keyboardVolume: 100, mouseVolume: 100, tabletVolume: 100,
      speakerDevice: null, speakerDeviceName: null, keyboardSound: defaultSoundPack("Key"), mouseSound: defaultSoundPack("Mouse"), tabletSound: defaultSoundPack("Pen"),
      listenSelf: false, othersUseMySounds: false, spatialAudio: true, channelBalance: 60 });
    resetDialogOpen = false; void applyAudioOutput(""); void persist(); render();
  });
  document.querySelector("#cancel-reset")?.addEventListener("click", () => { resetDialogOpen = false; render(); });
  document.querySelector("#change-nickname")?.addEventListener("click", () => {
    if (view === "session") { accountDialog = "changeNickname"; render(); }
    else showPrompt("nickname", settings.nickname || "", "", true);
  });
  document.querySelector("#logout")?.addEventListener("click", () => { accountDialog = "logout"; render(); });
  document.querySelector("#account-cancel")?.addEventListener("click", () => { accountDialog = ""; render(); });
  document.querySelector("#account-confirm")?.addEventListener("click", async () => {
    const action = accountDialog; accountDialog = "";
    if (action === "logout") {
      settings.username = null; settings.token = null; settings.nickname = ""; settings.isGuest = false;
      settingsOpen = false; await persist(); showPrompt("username");
    } else {
      if (view === "session") { view = "home"; roomCode = ""; }
      settingsOpen = false; showPrompt("nickname", settings.nickname || "", "", true);
    }
  });
}

function closeDropdowns(except) {
  document.querySelectorAll(".dropdown.open").forEach(dropdown => { if (dropdown !== except) dropdown.classList.remove("open", "up"); });
}

function bindDropdowns(content) {
  document.querySelectorAll(".dropdown").forEach(dropdown => {
    const button = dropdown.querySelector(".dd-button");
    const list = dropdown.querySelector(".dd-list");
    const key = dropdown.dataset.dd;
    button.addEventListener("click", async event => {
      event.stopPropagation();
      if (dropdown.classList.contains("open")) { closeDropdowns(); return; }
      closeDropdowns(dropdown);
      if (key === "speakerDevice") {
        await loadAudioDevices(true);
        fillSpeakerList(dropdown);
      }
      dropdown.classList.add("open");
      const buttonRect = button.getBoundingClientRect();
      const contentRect = content.getBoundingClientRect();
      const listHeight = list.offsetHeight * buttonRect.height / Math.max(button.offsetHeight, 1);
      const below = contentRect.bottom - buttonRect.bottom;
      const above = buttonRect.top - contentRect.top;
      dropdown.classList.toggle("up", below < listHeight + 8 && above > below);
      list.querySelector(".selected")?.scrollIntoView({ block: "nearest" });
    });
    list.addEventListener("click", async event => {
      const item = event.target.closest("li");
      if (!item) return;
      event.stopPropagation();
      settings[key] = item.dataset.value;
      if (key === "speakerDevice") {
        settings.speakerDevice = item.dataset.value || null;
        settings.speakerDeviceName = settings.speakerDevice ? item.textContent : null;
      }
      list.querySelectorAll("li").forEach(li => li.classList.toggle("selected", li === item));
      button.querySelector("span").textContent = item.textContent;
      closeDropdowns();
      await persist();
      if (key === "speakerDevice") await applyAudioOutput(settings.speakerDevice || "");
    });
  });
  document.querySelector("#settings-overlay").addEventListener("pointerdown", event => { if (!event.target.closest(".dropdown")) closeDropdowns(); });
}

function fillSpeakerList(dropdown) {
  const list = dropdown.querySelector(".dd-list");
  const current = settings.speakerDevice || "";
  const choices = [["", "Windows 기본 설정"], ...audioDevices.map(device => [device.deviceId, device.label])];
  list.replaceChildren(...choices.map(([id, name]) => {
    const li = document.createElement("li");
    li.setAttribute("role", "option");
    li.dataset.value = id;
    li.textContent = name;
    if (id === current) li.className = "selected";
    return li;
  }));
}

function updatePopupMarkup() {
  if (!updateInfo) return "";
  const busy = updateStatus === "downloading";
  const text = busy ? (updateProgress >= 100 ? "설치하고 다시 시작하는 중..." : `업데이트 받는 중... ${updateProgress}%`) : updateStatus === "error" ? "업데이트에 실패했어요." : "새로운 버전을 사용할 수 있어요.";
  return `<div class="update-popup" id="update-popup" role="status"><span id="update-text">${text}</span>${busy ? "" : `<button class="update-button" id="update-button">${updateStatus === "error" ? "다시 시도" : "업데이트"}</button>`}</div>`;
}

function bindUpdatePopup() {
  document.querySelector("#update-button")?.addEventListener("click", () => { void startUpdate(); });
}

function refreshUpdatePopup() {
  document.querySelector("#update-popup")?.remove();
  document.querySelector("#app")?.insertAdjacentHTML("beforeend", updatePopupMarkup());
  bindUpdatePopup();
}

async function startUpdate() {
  if (!updateInfo || updateStatus === "downloading") return;
  updateStatus = "downloading";
  updateProgress = 0;
  refreshUpdatePopup();
  try {
    await invoke("apply_update", { info: updateInfo });
  } catch (error) {
    updateStatus = "error";
    diagnosticLog(`update failed: ${String(error)}`);
    refreshUpdatePopup();
    showToast(`업데이트에 실패했습니다. (${String(error?.message || error)})`);
  }
}

async function checkForUpdate() {
  if (updateStatus === "downloading") return;
  try {
    const info = await invoke("check_update", { serverUrl: settings.serverUrl });
    if (info && (!updateInfo || updateInfo.version !== info.version || updateInfo.sha256 !== info.sha256)) {
      updateInfo = info; updateStatus = "idle"; refreshUpdatePopup();
    }
  } catch (error) { diagnosticLog(`update check failed: ${String(error)}`); }
}

const UPDATE_CHECK_INTERVAL_MS = 2 * 60 * 60 * 1000;

async function persist() {
  try { await invoke("save_settings", { settings }); } catch (error) { console.error(error); }
}

async function readOutputDevices() {
  const devices = await navigator.mediaDevices.enumerateDevices();
  return devices.filter(device => device.kind === "audiooutput" && device.deviceId && device.deviceId !== "default" && device.deviceId !== "communications");
}

async function loadAudioDevices(unlockLabels = false) {
  if (!navigator.mediaDevices?.enumerateDevices) return;
  try {
    let outputs = await readOutputDevices();
    if (unlockLabels && (outputs.length === 0 || outputs.some(device => !device.label)) && navigator.mediaDevices.getUserMedia) {
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
        stream.getTracks().forEach(track => track.stop());
        outputs = await readOutputDevices();
      } catch (error) { console.warn("오디오 장치 이름 권한을 얻지 못했습니다.", error); }
    }
    audioDevices = outputs.map((device, index) => ({ deviceId: device.deviceId, label: device.label || `출력 장치 ${index + 1}` }));
    if (settings.speakerDevice && !audioDevices.some(device => device.deviceId === settings.speakerDevice)) {
      audioDevices.unshift({ deviceId: settings.speakerDevice, label: settings.speakerDeviceName || "현재 선택된 출력 장치" });
    }
  } catch (error) { console.warn("오디오 출력 장치 목록을 읽지 못했습니다.", error); }
}

async function unlockAudio() {
  try {
    if (!audioContext) audioContext = new AudioContext();
    if (audioContext.state === "suspended") await audioContext.resume();
    diagnosticLog(`audio unlocked by user gesture; context=${audioContext.state}`);
    if (settings.speakerDevice) await applyAudioOutput(settings.speakerDevice, false);
  } catch (error) {
    console.error("오디오를 시작하지 못했습니다.", error);
    diagnosticLog(`audio unlock failed: ${String(error)}`);
  }
}

async function applyAudioOutput(deviceId, showErrors = true) {
  try {
    if (!audioContext) audioContext = new AudioContext();
    if (typeof audioContext.setSinkId !== "function") {
      if (deviceId && showErrors) showToast("현재 WebView에서 출력 장치 선택을 지원하지 않습니다.");
      return false;
    }
    await audioContext.setSinkId(deviceId || "default");
    if (audioContext.state === "suspended") await audioContext.resume();
    return true;
  } catch (error) {
    console.error("오디오 출력 장치 변경 실패", error);
    if (showErrors) showToast("선택한 출력 장치로 소리를 내보내지 못했습니다.");
    return false;
  }
}
function escapeHtml(value) { return String(value).replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c])); }

async function initialize() {
  try {
    const path = await invoke("get_diagnostic_log_path");
    diagnosticLog(`diagnostic logging active; file=${path}`);
  } catch (error) { console.warn("진단 로그 위치를 확인하지 못했습니다.", error); }
  await installGlobalInputListener();
  try { appVersion = await invoke("app_version"); } catch (error) { console.warn(error); }
  try {
    await listen("update-progress", event => {
      const { received = 0, total = 0 } = event.payload || {};
      updateProgress = total > 0 ? Math.min(100, Math.floor(received * 100 / total)) : 0;
      const label = document.querySelector("#update-text");
      if (label && updateStatus === "downloading") label.textContent = updateProgress >= 100 ? "설치하고 다시 시작하는 중..." : `업데이트 받는 중... ${updateProgress}%`;
    });
  } catch (error) { console.warn(error); }
  try { settings = { ...initialSettings, ...await invoke("load_settings") }; } catch (error) { console.error(error); }
  document.addEventListener("pointerdown", () => {
    if (settings.listenSelf) void unlockAudio();
  }, { once: true, capture: true });
  await loadAudioDevices();
  navigator.mediaDevices?.addEventListener?.("devicechange", () => { void loadAudioDevices().then(() => { if (settingsOpen) render(); }); });
  if (!settings.serverUrl) settings.serverUrl = initialSettings.serverUrl;
  setInterval(() => { void checkForUpdate(); }, UPDATE_CHECK_INTERVAL_MS);
  let correctedSoundPacks = false;
  if (!soundPackHasAudio("Key", settings.keyboardSound)) { settings.keyboardSound = defaultSoundPack("Key"); correctedSoundPacks = true; }
  if (!soundPackHasAudio("Mouse", settings.mouseSound)) { settings.mouseSound = defaultSoundPack("Mouse"); correctedSoundPacks = true; }
  if (!soundPackHasAudio("Pen", settings.tabletSound)) { settings.tabletSound = defaultSoundPack("Pen"); correctedSoundPacks = true; }
  if (correctedSoundPacks) await persist();
  try { await invoke("set_minimize_to_tray", { enabled: settings.minimizeToTray }); } catch (error) { console.error(error); }
  await startFlow();
}

async function serverReachable() {
  try { return await invoke("ping_server", { serverUrl: settings.serverUrl }); }
  catch (error) { return false; }
}

function showOffline() {
  view = "offline";
  render();
  clearInterval(offlineTimer);
  offlineTimer = setInterval(async () => {
    if (view !== "offline") { clearInterval(offlineTimer); offlineTimer = null; return; }
    if (await serverReachable()) {
      clearInterval(offlineTimer);
      offlineTimer = null;
      await startFlow();
    }
  }, 30000);
}

async function startFlow() {
  if (!(await serverReachable())) { showOffline(); return; }
  void checkForUpdate();
  if (settings.isGuest && settings.nickname) {
    view = "home"; render(); return;
  }
  if (settings.token) {
    try {
      const me = await callApi("GET", "api/me");
      settings.username = me.username || settings.username;
      if (me.nickname) settings.nickname = me.nickname;
      if (settings.nickname) { await openHome(); return; }
      await persist(); showPrompt("nickname"); return;
    } catch (error) {
      if (String(error).includes("unauthorized") || String(error).includes("http_401")) {
        settings.username = null; settings.token = null; settings.nickname = ""; settings.isGuest = false;
        await persist(); showPrompt("username", "", "로그인이 만료되었어요. 다시 로그인해주세요."); return;
      }
      showOffline(); return;
    }
  }
  showPrompt("username");
}
initialize();
