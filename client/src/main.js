import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./style.css";
import { parseYamlLite, launchChangelogEntries, changelogMarkup, bindChangelogDialog as bindChangelogViewer } from "./changelog.js";
import { LEFT_GRACE_MS, rememberSeat, findReturnSeat, latestReturnSeat, forgetSeat, returnSeats } from "./seat-returns.js";

// Cloudroom is a canvas-like desktop UI; suppress WebView's generic image actions.
document.addEventListener("contextmenu", event => event.preventDefault());

const W = 951;
const H = 692;
// 이모지는 폴더로 용도를 나눈다.
//  - emoji_system : 시스템이 쓰는 이모지(음소거 1f507, 자리비움 1f634 등). 프로필 피커에 나오지 않는다.
//  - emoji_profile: 프로필 이모지 피커에 나오는 이모지 전체.
//  - emoji_profile_custom: 이모지 ID가 아닌 직접 만든 이모지. 프로필에 쓰이고 피커의 맨 아래에 나온다.
const emojiIdMap = urls => new Map(Object.entries(urls).map(([path, url]) => [path.split("/").pop().replace(/\.(png|svg)$/i, ""), url]));
const emojiSystem = emojiIdMap(import.meta.glob("../assets/emoji_system/*.{png,svg}", { eager: true, query: "?url", import: "default" }));
const emojiProfile = emojiIdMap(import.meta.glob("../assets/emoji_profile/*.{png,svg}", { eager: true, query: "?url", import: "default" }));
const emojiCustom = emojiIdMap(import.meta.glob("../assets/emoji_profile_custom/*.{png,svg}", { eager: true, query: "?url", import: "default" }));
const changelogFiles = import.meta.glob("../changelog.{yaml,yml}", { eager: true, query: "?raw", import: "default" });
const DEFAULT_EMOJI = "1f4a7";
const MUTED_EMOJI = "1f507"; // 내 클라이언트에서 음소거한 사용자에게만 보이는 이모지
const emojiIds = [...[...emojiProfile.keys()].sort(), ...[...emojiCustom.keys()].filter(id => !emojiProfile.has(id)).sort()]; // 프로필 이모지 피커(직접 만든 이모지는 맨 아래)
function emojiSrc(id) { return emojiSystem.get(id) || emojiProfile.get(id) || emojiCustom.get(id) || emojiProfile.get(DEFAULT_EMOJI) || ""; }
function emojiImg(id) { return `<img class="emoji" src="${emojiSrc(id)}" alt="" draggable="false">`; }
const soundAssetUrls = import.meta.glob("../resources/sounds/**/*.wav", { eager: true, query: "?url", import: "default" });
const soundPackManifests = import.meta.glob("../resources/sounds/**/pack.json", { eager: true, import: "default" });

const DEVICE_FOLDERS = { Key: "Device_Keyboard", Mouse: "Device_Mouse", Pen: "Device_Pen" };
const CHAT_SCALE_MIN = 80;
const CHAT_SCALE_MAX = 150;
// 채널 밸런스 비율의 범위(내 쪽 : 반대쪽). 55:45 아래로 내리면 밸런스를 쓰지 않는 상태와 거의 같아지므로 막는다.
const BALANCE_MIN = 55;
const BALANCE_MAX = 90;
const NOTIFICATION_FOLDER = "Notifications";
const stripOrder = name => name.replace(/^\d+_/, "");

function discoverSoundPacks() {
  const packs = { Key: [], Mouse: [], Pen: [] };
  const categoryByFolder = Object.fromEntries(Object.entries(DEVICE_FOLDERS).map(([category, folder]) => [folder.toLowerCase(), category]));
  for (const [manifestPath, metadata] of Object.entries(soundPackManifests)) {
    const normalized = manifestPath.replaceAll("\\", "/");
    const match = normalized.match(/\/sounds\/(Device_Keyboard|Device_Mouse|Device_Pen)\/([^/]+)\/pack\.json$/i);
    if (!match) continue;
    const category = categoryByFolder[match[1].toLowerCase()];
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

function localizedName(value) {
  return typeof value === "string" ? value : value?.ko || value?.en || "";
}

function discoverNotifications() {
  const labels = {};
  for (const [manifestPath, metadata] of Object.entries(soundPackManifests)) {
    if (!new RegExp(`/sounds/${NOTIFICATION_FOLDER}/pack\\.json$`, "i").test(manifestPath.replaceAll("\\", "/"))) continue;
    for (const [key, value] of Object.entries(metadata || {})) {
      const id = stripOrder(key.replace(/\.wav$/i, "")).toLowerCase();
      labels[id] = localizedName(value?.name ?? value);
    }
  }
  const items = [];
  for (const [path, url] of Object.entries(soundAssetUrls)) {
    const match = path.replaceAll("\\", "/").match(new RegExp(`/sounds/${NOTIFICATION_FOLDER}/([^/]+)\\.wav$`, "i"));
    if (!match) continue;
    const stem = match[1];
    const order = stem.match(/^(\d+)_/);
    const id = stripOrder(stem).toLowerCase();
    items.push({ id, url, order: order ? Number(order[1]) : Number.MAX_SAFE_INTEGER, stem, name: labels[id] || stripOrder(stem) });
  }
  items.sort((a, b) => a.order - b.order || a.stem.localeCompare(b.stem));
  return items;
}

const notificationSounds = discoverNotifications();
const notificationUrl = id => notificationSounds.find(item => item.id === id)?.url || null;
// System 폴더의 소리(음소거/음소거 해제 안내음). 알림음 목록과 설정에는 나오지 않는다.
const SYSTEM_FOLDER = "System";
const systemSoundUrl = id => Object.entries(soundAssetUrls).find(([path]) => new RegExp(`/sounds/${SYSTEM_FOLDER}/${id}\\.wav$`, "i").test(path.replaceAll("\\", "/")))?.[1] || null;
function soundPackHasAudio(category, id) {
  const pack = (soundPacks[category] || []).find(candidate => candidate.id === id);
  if (!pack) return false;
  const directory = `/sounds/${DEVICE_FOLDERS[category]}/${pack.folder}/`.toLowerCase();
  return Object.keys(soundAssetUrls).some(path => path.replaceAll("\\", "/").toLowerCase().includes(directory));
}
function defaultSoundPack(category) {
  const packs = soundPacks[category] || [];
  const firstWithAudio = packs.find(pack => soundPackHasAudio(category, pack.id));
  return firstWithAudio?.id || packs[0]?.id || "";
}
// 설정을 바꾸지 않았을 때의 기본값. (토글은 따로 적어두지 않은 항목은 모두 꺼짐)
const defaultSoundSettings = () => ({
  volume: 30, keyboardVolume: 100, mouseVolume: 80, tabletVolume: 80,
  speakerDevice: null, speakerDeviceName: null,
  keyboardSound: defaultSoundPack("Key"), mouseSound: defaultSoundPack("Mouse"), tabletSound: defaultSoundPack("Pen"),
  listenSelf: false, othersUseMySounds: false, muteOnIdle: false, muteNotificationsOnMute: false, spatialAudio: true, channelBalanceEnabled: true, channelBalance: 60,
});
// 설정 창에서 바꿀 수 있는 모든 값의 기본값. "설정 초기화"가 이 값으로 되돌린다. (계정, 구름 기록 같은 값은 포함하지 않는다)
const defaultPreferences = () => ({
  theme: "cloudroom", systemTheme: false, lightTheme: "cloudroom", darkTheme: "darkcloud", ...defaultSoundSettings(),
  minimizeToTray: true, menuBarOnlyOnClose: false, sleepOnMinimize: true, notificationSounds: {}, chatTrayNotify: true, chatTaskbarFlash: true, startWithSystem: false, idleMinutes: 30, chatScale: 100, use24h: false, randomAlphaRows: true, logEnabled: false, inputLogEnabled: false,
});
const initialSettings = {
  serverUrl: "https://cr.nanliburusu.com/", username: null, token: null, isGuest: false,
  nickname: "", handle: null, emoji: DEFAULT_EMOJI, ...defaultPreferences(),
  lastSeenVersion: null, leftAt: null, userVolumes: {}, resumeCode: null, resumeKey: null,
  seatReturns: [], windowWidth: 951, windowHeight: 692, roomTicket: null,
  pinPublic: false, pinChat: false, gid: null,
};
const SHOW_EFFECTS = true;
const SHOW_TABLET = false;
// "최소화 시 절전 모드"는 WebView2(Windows) 메모리 모드 전환이라 macOS에서는 의미가 없어 숨긴다.
const IS_MAC = /Macintosh|Mac OS X/.test(navigator.userAgent);
// 설정 화면 스크롤 영역 아래쪽 여백(위쪽 첫 제목 여백과 동일)
const SETTINGS_BOTTOM_PAD = 25;
const ROW_TOP = 76;
const ROW_STEP = 44;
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
let sessionDisconnect = Promise.resolve();
let sessionFallback = null;
let pendingSessionEvents = [];
let roomAckTimer;
let sessionMembers = [];
let mySlot = -1;
let sessionIntent = "create";
let roomPublic = false;
let roomChat = false;
let chatLockAt = 0; // 이 시각(ms)이 지나면 채팅을 다시 끌 수 없다. (켠 뒤 5분)
let chatLockTimer;
let publicDialogOpen = false;
let pinTipOpen = false;
let returnDialogOpen = false;
let chatLog = []; // 서버에 저장되지 않으므로 들어온 뒤에 받은 메시지만 가진다.
let chatDialogOpen = false;
let chatDraft = "";
const CHAT_LOG_MAX = 1000;
const UNREAD_MARKER_RATIO = 0.2; // 읽지 않은 메시지 표시가 채팅창 위에서 이 비율 위치에 올 때까지만 자동으로 스크롤한다.
const CHAT_PAGE = 100; // 한 번에 그리는 채팅 수. 위로 스크롤하면 이만큼씩 더 그린다.
const CHAT_GROUP_MS = 5 * 60 * 1000;
const CHAT_CACHE_KEY = "cloudroom.chatCache";
// 한 번만 보여 주는 안내("public", "chat", "pinTip")를 이미 봤는지. settings.json이 아니라 webview 저장소에 이름만 남긴다.
// 저장소를 쓸 수 없으면 이번 실행 동안만 기억한다.
const NOTICES_KEY = "cloudroom.seenNotices";
const seenNoticesInMemory = new Set();
function noticeSeen(name) {
  if (seenNoticesInMemory.has(name)) return true;
  try { return JSON.parse(localStorage.getItem(NOTICES_KEY) || "[]").includes(name); } catch { return false; }
}
function markNoticeSeen(name) {
  seenNoticesInMemory.add(name);
  try {
    const seen = JSON.parse(localStorage.getItem(NOTICES_KEY) || "[]");
    if (!seen.includes(name)) localStorage.setItem(NOTICES_KEY, JSON.stringify([...seen, name]));
  } catch { }
}
const CHAT_INPUT_MIN = 42;
const CHAT_INPUT_MAX = 130; // 5줄 (줄 높이 22px × 5 + 위아래 여백 20px)
const CHAT_COOLDOWN_MS = 5000;
let chatBlockedUntil = 0;
let chatLocalBlocks = 0;
let chatSentTimes = [];
const CHAT_BURST_COUNT = 10;
const CHAT_WINDOW_MS = 10000;
let lastChatText = "";
let calmOn = false;
let calmExclamations = 3;
let chatBlockResetTimer = 0;
let chatCooldownTimer = 0;
let chatScrollState = { stick: true, top: 0 };
let chatSuppressUntil = 0;
let chatShown = CHAT_PAGE; // chatLog 끝에서부터 화면에 그리고 있는 채팅 수
let chatInputScroll = null;
let roomHost = -1;
const seatBySlot = new Map();
const SEAT_X = [-1, -1 / 3, 1 / 3, 1];
let optionsOpen = false;
let mutePopupOpen = false; // 음소거 버튼의 음량 슬라이더 팝업이 열려 있는지
let leaveDialogOpen = false;
let emojiPickerOpen = false;
let profileEmojiPicker = false; // 구름에서 내 프로필을 보다가 아이콘을 바꾸는 중
let promptFromSettings = false;
let lockTimer = null;
let profileData = null;
let profileTimer;
const sessionVolumes = new Map();
let noticeAnchor = null; // 홈 화면에서 알림을 띄울 버튼: "find" | "join" | null(창 맨 위)
let noticeTimer;
let sleeping = false; // 자리비움 여부. 판단은 Rust가 하고, 바뀌면 "presence" 이벤트로 알려 준다.
// 서버 연결이 끊기면 현재 화면 위에 닫을 수 없는 팝업을 띄운다. 구름 안에서 끊겼다면 reconnecting도 켜진다.
let offline = false;
let reconnecting = false;
let offlineRemaining = 0;
let offlineBusy = false;
const IDLE_CHOICES = [[15, "15분"], [30, "30분"], [60, "1시간"]];
const sleepAfterMs = () => (IDLE_CHOICES.some(([minutes]) => minutes === Number(settings.idleMinutes)) ? Number(settings.idleMinutes) : 30) * 60 * 1000;
const SLEEP_EMOJI = "1f634";
let settingsScrollReset = false;
let copyTipTimer, copyHintTimer;
let lastInputSent = 0;
let globalInputUnlisten = null;
let audioContext = null;
let nativeAudio = false;
let audioBuffers = new Map();
let audioDevices = [];
let offlineTimer = null;
let updateInfo = null;
let updateStatus = "idle";
let updateProgress = 0;
let appVersion = "0.1.0";
let buildHash = ""; // 개발 빌드(npm run build:dev)에서만 값이 있다.
let buildInfo = null;
const diagnosticLogTimes = new Map();
const adjectives = "가냘픈,가엾은,거센,거친,게으른,고마운,고운,귀여운,기쁜,난데없는,날랜,날카로운,너그러운,늦은,더운,덜된,동그란,뒤늦은,뛰어난,뜨거운,메스꺼운,무거운,무딘,무른,무서운,미끄러운,미운,바쁜,반가운,밝은,보드라운,부드러운,빠른,뽀얀,뿌연,새로운,서툰,성가신,센,수줍은,쏜살같은,아름다운,아쉬운,아픈,엄청난,여유로운,의심스러운,점잖은,조그만,지혜로운,짓궂은,푸른,한결같은,흐린,희망찬,한가로운".split(",");
const animals = "고양이,강아지,거북이,토끼,뱀,사자,호랑이,표범,치타,하이에나,기린,코끼리,코뿔소,하마,악어,펭귄,부엉이,올빼미,곰,돼지,소,닭,독수리,타조,고릴라,오랑우탄,침팬지,원숭이,코알라,캥거루,고래,상어,칠면조,직박구리,쥐,청설모,메추라기,앵무새,삵,스라소니,판다,오소리,오리,거위,백조,두루미,고슴도치,두더지,아홀로틀,맹꽁이,너구리,개구리,두꺼비,카멜레온,이구아나,노루,제비,까치,고라니,수달,당나귀,순록,염소,공작,바다표범,들소,박쥐,참새,물개,바다사자,살모사,구렁이,얼룩말,산양,멧돼지,카피바라,도롱뇽,북극곰,퓨마,미어캣,코요테,라마,딱따구리,기러기,비둘기,스컹크,돌고래,까마귀,매,낙타,여우,사슴,늑대,재규어,알파카,양,다람쥐,담비".split(",");

function inputLog(message, key = message, intervalMs = 0) {
  if (!settings.inputLogEnabled) return;
  diagnosticLog(message, key, intervalMs);
}

function diagnosticLog(message, key = message, intervalMs = 0) {
  if (!settings.logEnabled) return;
  const now = Date.now();
  if (intervalMs && now - (diagnosticLogTimes.get(key) || 0) < intervalMs) return;
  diagnosticLogTimes.set(key, now);
  console.info(`[Cloudroom] ${message}`);
  void invoke("write_diagnostic_log", { message }).catch(error => console.warn("Cloudroom 로그 기록 실패", error));
}

const cloudPathObject = new Path2D(cloudPath);
function drawCloud(ctx, x, y, scale, alpha, sigma) {
  ctx.save();
  ctx.translate(x, y);
  ctx.scale(scale, scale);
  ctx.shadowColor = `rgba(${themeColor("--cloud-shadow-rgb", "79, 123, 153")}, ${alpha})`;
  ctx.shadowBlur = sigma * 3;
  ctx.shadowOffsetY = 6;
  ctx.fillStyle = themeColor("--cloud-base", "#f3f9ff");
  ctx.fill(cloudPathObject);
  ctx.shadowColor = "transparent";
  ctx.shadowBlur = 0;
  const shade = ctx.createLinearGradient(0, 8, 0, 318);
  shade.addColorStop(0, themeColor("--cloud-top", "#ffffff"));
  shade.addColorStop(1, themeColor("--cloud-bottom", "#eff8ff"));
  ctx.fillStyle = shade;
  ctx.fill(cloudPathObject);
  ctx.restore();
}

// 배경(하늘) 색은 테마의 --sky 변수를 따른다.
function themeColor(name, fallback) {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
}

function skyColor() {
  return themeColor("--sky", "#66ccff");
}

function paintSky(canvas, firstCloudY) {
  const ctx = canvas.getContext("2d", { alpha: false });
  ctx.fillStyle = skyColor();
  ctx.fillRect(0, 0, W, H);
  if (firstCloudY !== null) drawCloud(ctx, -66.0667, firstCloudY, 1, 0.06, 3.742);
  drawCloud(ctx, 306.33, 295.56, 1.3906, 0.09, 6);
}
paintSky(backgroundCanvas, 130.9);

const HOME_CLOUD_Y = 100.9;
const homeBackgroundCanvas = document.createElement("canvas");
homeBackgroundCanvas.id = "sky";
homeBackgroundCanvas.width = W;
homeBackgroundCanvas.height = H;
paintSky(homeBackgroundCanvas, null);

const CLOUD_ART_LEFT = -80;
const CLOUD_ART_TOP = 70;
const cloudArtCanvas = document.createElement("canvas");
cloudArtCanvas.width = 600;
cloudArtCanvas.height = 420;
drawCloud(cloudArtCanvas.getContext("2d"), -66.0667 - CLOUD_ART_LEFT, HOME_CLOUD_Y - CLOUD_ART_TOP, 1, 0.06, 3.742);

// 테마 목록. 라이트 모드와 다크 모드에서 고를 수 있는 테마는 따로 정한다.
const THEMES = [["cloudroom", "구름"], ["darkcloud", "먹구름"], ["pastel", "파스텔"]];
const LIGHT_THEMES = ["cloudroom", "pastel"];
const DARK_THEMES = ["darkcloud"];
const themeName = id => THEMES.find(([key]) => key === id)?.[1] || "";
const pickTheme = (id, allowed, fallback) => allowed.includes(id) ? id : fallback;
const systemPrefersDark = () => window.matchMedia?.("(prefers-color-scheme: dark)").matches === true;
// "시스템 연동 테마"를 켜면 시스템의 라이트/다크 모드에 따라 고른 테마를 쓴다.
function effectiveTheme() {
  if (settings.systemTheme) {
    return systemPrefersDark() ? pickTheme(settings.darkTheme, DARK_THEMES, "darkcloud") : pickTheme(settings.lightTheme, LIGHT_THEMES, "cloudroom");
  }
  return pickTheme(settings.theme, THEMES.map(([id]) => id), "cloudroom");
}

function applyTheme() {
  document.documentElement.dataset.theme = effectiveTheme();
  paintSky(backgroundCanvas, 130.9);
  paintSky(homeBackgroundCanvas, null);
  const ctx = cloudArtCanvas.getContext("2d");
  ctx.clearRect(0, 0, cloudArtCanvas.width, cloudArtCanvas.height);
  drawCloud(ctx, -66.0667 - CLOUD_ART_LEFT, HOME_CLOUD_Y - CLOUD_ART_TOP, 1, 0.06, 3.742);
}

function displayName() {
  const nickname = settings.nickname?.trim();
  if (nickname) return nickname;
  return settings.handle ? `@${settings.handle}` : "게스트";
}

const chatScalePercent = () => Math.max(CHAT_SCALE_MIN, Math.min(CHAT_SCALE_MAX, Number(settings.chatScale) || 100));

// 구름 그림과 홈 화면은 창에 맞춰 가로세로 비율을 지킨 채 커진다(--scale). 구름 안의 목록과 채팅은 영역만 창을 따라 커지고,
// 글자와 사용자 크기는 창과 상관없이 그대로다(채팅 글자만 설정의 채팅 메시지 크기를 따른다).
// --k는 창 배율이다. 영역을 --k배 크기로 만들고 1/--k로 줄여 그리면 화면에서 원래 크기가 된다.
function resizeStage() {
  const fit = Math.max(window.innerWidth / W, window.innerHeight / H);
  document.querySelector("#stage")?.style.setProperty("--scale", fit);
  const root = document.querySelector("#app");
  root?.style.setProperty("--k", fit);
  root?.style.setProperty("--chat-zoom", chatScalePercent() / 100);
  layoutSession(root, fit);
}

// 구름 안 영역(참가자 목록, 채팅)의 자리를 구한다. 구름 그림은 창을 덮도록 커지므로 창 비율에 따라 위아래나 좌우가 잘린다.
// 영역이 잘려 나간 쪽으로 밀려나지 않도록, 설계 자리와 창에 실제로 보이는 범위(스테이지 좌표) 안쪽을 비교해 더 안쪽으로 맞춘다.
// 길이는 화면 픽셀 기준으로(--k배) 넘기고 CSS가 1/--k로 줄여 그린다.
// 채팅이 켜진 구름의 참가자 목록은 기준 자리에서 왼쪽으로 MEMBERS_LEFT_EXTRA만큼 더 쓰고, 폭은 227px이다(style.css의 .members-area.single).
// 채팅은 기준 자리에서 MEMBERS_CHAT_OFFSET 떨어진 곳에서 시작한다. (모두 px)
const MEMBERS_LEFT_EXTRA = 16;
const MEMBERS_CHAT_OFFSET = 219;
const CHAT_MIN_WIDTH = 250;
function layoutSession(root, k) {
  if (!root) return;
  const visW = window.innerWidth / k;
  const visH = window.innerHeight / k;
  const visLeft = W / 2 - visW / 2;
  const visRight = W / 2 + visW / 2;
  const visTop = H / 2 - visH / 2;
  const visBottom = H / 2 + visH / 2;
  const top = Math.max(74 + SESSION_CLOUD_DY, visTop + 20);
  const bottom = Math.max(top + 140 / k, Math.min(537 + SESSION_CLOUD_DY, visBottom - 74 / k));
  const left = Math.max(190, visLeft + 20);
  const right = Math.max(left + (MEMBERS_CHAT_OFFSET + CHAT_MIN_WIDTH) / k, Math.min(825, visRight - 20));
  const set = (name, value) => root.style.setProperty(name, `${value}px`);
  set("--m-top", top);
  set("--m-ih", (bottom - top) * k);
  set("--m-left-single", left - MEMBERS_LEFT_EXTRA / k);
  set("--m-left", (left + Math.min(762, right)) / 2 - 286 / k); // 채팅이 꺼진 2열 목록은 보이는 범위의 가운데에 둔다.
  set("--c-top", top + 7);
  set("--c-ih", (bottom - top - 7) * k);
  set("--c-left", left + MEMBERS_CHAT_OFFSET / k);
  set("--c-iw", Math.max(CHAT_MIN_WIDTH, (right - left) * k - MEMBERS_CHAT_OFFSET));
}

// 목록과 채팅이 들어갈 만큼의 구름 크기(창 배율)를 요구하는 최소 창 크기.
const MIN_FIT = 0.75;
async function applyMinWindowSize() {
  const width = Math.max(517, Math.ceil(W * MIN_FIT));
  const height = Math.max(450, Math.ceil(H * MIN_FIT));
  try { await invoke("set_min_window_size", { width, height }); } catch (error) { diagnosticLog(`min window size failed: ${String(error)}`); }
}
window.addEventListener("resize", () => {
  resizeStage();
  const body = chatScrollBody();
  if (!body) return;
  fitChatNicks(body);
  if (chatScrollState.stick) setChatScroll(body, body.scrollHeight);
  else updateEdgeFades(body.parentElement);
});

function render() {
  // 음소거는 구름 안에서만 유효하다. 구름을 나가거나 메인 메뉴로 오면(앱을 켠 직후 포함) 풀린다.
  if (view !== "session" && settings.muteOthers) { settings.muteOthers = false; void persist(); }
  changelogCleanup?.();
  changelogCleanup = null;
  if (!settingsOpen) emojiPickerOpen = false;
  if (!profileData || view !== "session") profileEmojiPicker = false;
  const keepScroll = settingsOpen && !settingsScrollReset ? (document.querySelector(".settings-content")?.scrollTop || 0) : 0;
  settingsScrollReset = false;
  const refocusChat = document.activeElement?.id === "chat-input" && !chatDialogOpen && !leaveDialogOpen && !profileData && !settingsOpen;
  const app = document.querySelector("#app");
  // 더보기 옵션 팝업은 다시 그리지 않고 그대로 둔다. (채팅을 켜고 끌 때 화면 전체를 다시 그려도 토글 애니메이션이 보이도록)
  const keptOptions = view === "session" && !settingsOpen ? document.querySelector("#session-options") : null;
  // 이미 떠 있던 팝업은 다시 그려져도 나타나는 애니메이션을 다시 재생하지 않는다.
  const modalKey = el => el.id || el.textContent.trim().slice(0, 40);
  const shownModals = new Set([...document.querySelectorAll(".modal-backdrop")].map(modalKey));
  app.innerHTML = `<div id="stage" style="--scale:1">
    <div class="sky-holder"></div>
    ${view === "prompt" ? promptMarkup() : view === "home" ? homeMarkup() : sessionMarkup()}
    ${settingsOpen ? settingsMarkup() : ""}
  </div>
  ${updatePopupMarkup()}
  ${view === "session" && !settingsOpen ? sessionControlsMarkup() : ""}
  ${offline && !settingsOpen ? offlineMarkup() : ""}
  ${view === "prompt" ? "" : `<button class="droplet" id="options" aria-label="${settingsOpen ? "닫기" : "설정"}"><svg class="droplet-body" viewBox="0 0 36 49" aria-hidden="true"><path d="M18 1C13 10 2 20 2 31a16 16 0 0 0 32 0C34 20 23 10 18 1Z"/></svg>${settingsOpen ? '<svg class="droplet-x" viewBox="0 0 36 49" aria-hidden="true"><path d="M12 25 24 37M24 25 12 37"/></svg>' : '<span class="tip">설정</span>'}</button>`}
  ${resetDialogOpen ? `<div class="modal-backdrop" id="reset-dialog"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="reset-title"><p id="reset-title">설정에서 변경한 모든 값을\n초기화 할까요?</p><div><button class="modal-confirm" id="confirm-reset">초기화</button><button class="modal-cancel" id="cancel-reset">취소</button></div></section></div>` : ""}
  ${guestConfirmOpen ? `<div class="modal-backdrop"><section class="modal-card" role="dialog" aria-modal="true"><p>계정 없이도 사용할 수 있지만 일부 기능 사용에 제약이 있을 수 있습니다.</p><div><button class="modal-confirm" id="guest-confirm">확인</button><button class="modal-cancel" id="guest-cancel">취소</button></div></section></div>` : ""}
  ${accountDialog ? `<div class="modal-backdrop"><section class="modal-card" role="dialog" aria-modal="true"><p>${accountDialog === "logout" ? "정말 로그아웃 할까요?" : (accountDialog === "changeHandle" ? "사용자명을 변경하려면 구름에서 떠나야 해요." : "별명을 수정하려면 구름에서 떠나야 해요.")}</p><div><button class="modal-confirm" id="account-confirm">${accountDialog === "logout" ? "로그아웃" : "나가기"}</button><button class="modal-cancel" id="account-cancel">취소</button></div></section></div>` : ""}
  ${view === "session" && leaveDialogOpen ? leaveDialogMarkup() : ""}
  ${inputAccessDialog ? inputAccessMarkup() : ""}
  ${view === "session" && chatDialogOpen ? chatDialogMarkup() : ""}
  ${view === "session" && publicDialogOpen ? publicDialogMarkup() : ""}
  ${pinTipOpen ? pinTipMarkup() : ""}
  ${view === "home" && returnDialogOpen ? returnDialogMarkup() : ""}
  ${view === "session" && profileData ? profileDialogMarkup() : ""}
  ${view === "session" && profileData && profileEmojiPicker ? emojiPickerMarkup(true) : ""}
  ${changelogDialog ? changelogMarkup() : ""}
  <div id="toast" class="toast" role="status"></div>`;
  if (view !== "session") { leaveDialogOpen = false; chatDialogOpen = false; publicDialogOpen = false; }
  if (view !== "home") returnDialogOpen = false;
  const stage = document.querySelector("#stage");
  stage.querySelector(".sky-holder").append(view === "home" ? homeBackgroundCanvas : backgroundCanvas);
  document.querySelector(".cloud-art")?.append(cloudArtCanvas);
  resizeStage();
  document.querySelector("#options")?.addEventListener("click", () => { settingsOpen = !settingsOpen; render(); });
  bindUpdatePopup();
  bindLeaveDialog();
  bindInputAccessDialog();
  bindChatDialog();
  bindPublicDialog();
  bindPinTip();
  bindReturnDialog();
  bindProfileDialog();
  bindEmojiPicker();
  bindChangelogDialog();
  if (view === "prompt") bindPrompt(); else if (view === "home") bindHome(); else if (view === "session") bindSession();
  if (refocusChat) {
    const input = document.querySelector("#chat-input");
    if (input) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
  }
  if (settingsOpen) { bindSettings(); if (keepScroll) document.querySelector(".settings-content").scrollTop = keepScroll; }
  if (view === "home") void checkInputAccess();
  document.querySelectorAll(".modal-backdrop").forEach(el => { if (shownModals.has(modalKey(el))) el.classList.add("still"); });
  const freshOptions = keptOptions && document.querySelector("#session-options");
  if (freshOptions) {
    freshOptions.replaceWith(keptOptions);
    void keptOptions.offsetWidth; // 이전 상태로 한 번 그린 뒤 다음 프레임에 바뀐 상태로 맞춰 전환이 보이게 한다.
    requestAnimationFrame(syncSessionOptions);
  }
}

function homeMarkup() {
  const hour = new Date().getHours();
  const hello = hour >= 5 && hour < 12 ? "좋은 아침이에요" : hour < 18 && hour >= 12 ? "좋은 오후예요" : hour < 22 && hour >= 18 ? "좋은 저녁이에요" : "좋은 밤이에요";
  const nickname = displayName();
  return `<div class="greeting"><span>${hello}</span><span>${escapeHtml(nickname)} 님!</span></div>
    <button class="create-cloud" id="create-room" aria-label="구름 띄우기"><span class="cloud-art"></span><span class="create-label">구름 띄우기</span><span class="cloud-hit" style="clip-path:path('${cloudPath}')"></span></button>
    <div class="find-title">구름 찾기</div>
    <div class="code-entry"><input id="room-code" maxlength="6" autocomplete="off" placeholder="코드 입력" aria-label="코드 입력"><button id="join-room" class="enter-button" aria-label="참가"><svg viewBox="0 0 44 44" aria-hidden="true"><path d="M10 22h23M23 11l11 11-11 11"/></svg></button></div>
    <button class="search-button${latestReturnSeat(settings) ? " returning" : ""}" id="find-room" aria-label="공개된 구름 찾기"><svg viewBox="0 0 44 44" aria-hidden="true"><circle cx="19" cy="19" r="11"/><path d="M27.5 27.5 37 37"/></svg><span class="tip">공개된 구름 찾기</span></button>`;
}

// 설정 물방울만 이 팝업 위에 놓여 누를 수 있다. (style.css의 .offline-backdrop ~ .droplet)
function offlineMarkup() {
  return `<div class="modal-backdrop offline-backdrop"><section class="modal-card" role="alertdialog" aria-modal="true" aria-live="polite"><p>서버와 연결이 끊겼습니다.\n재연결 시도 중</p></section></div>`;
}

function returnDialogMarkup() {
  return `<div class="modal-backdrop" id="return-dialog"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="return-title"><p id="return-title">이전에 참가했던 구름으로 돌아갈까요?</p><div><button class="modal-confirm" id="return-confirm">돌아가기</button><button class="modal-cancel" id="return-random">무작위 참가</button></div></section></div>`;
}

function bindReturnDialog() {
  document.querySelector("#return-dialog")?.addEventListener("click", event => {
    if (event.target.id === "return-dialog") { returnDialogOpen = false; render(); }
  });
  document.querySelector("#return-confirm")?.addEventListener("click", () => {
    returnDialogOpen = false;
    const seat = latestReturnSeat(settings);
    render();
    if (seat) enterRoom("join", seat.code); else enterRoom("random");
  });
  document.querySelector("#return-random")?.addEventListener("click", () => { returnDialogOpen = false; render(); enterRoom("random"); });
}

// macOS 입력 모니터링 권한이 없으면 전역 입력 감지가 마우스와 보조 키만 받는다.
// 계정 설정을 마치고 메인 화면이 처음 보일 때, 그리고 구름에 들어갈 때마다 확인하고 없으면 팝업을 띄운다. 입장은 막지 않는다.
// 권한 상태는 1초마다 확인하므로 시스템 설정에서 허용하면 팝업이 알아서 닫힌다.
let inputAccessChecked = false;
let inputAccessDialog = false;
let inputAccessTimer = null;

async function promptInputAccess() {
  if (!IS_MAC || inputAccessDialog) return;
  try { if (await invoke("input_access")) return; } catch (error) { console.warn(error); return; }
  diagnosticLog("input access: macOS Input Monitoring not granted; showing popup");
  inputAccessDialog = true;
  render();
  // macOS가 아직 답을 기록하지 않았다면 시스템 프롬프트가 함께 뜬다. 이미 답했다면 [허용]을 눌러 시스템 설정으로 간다.
  void invoke("request_input_access", { openSettings: false }).catch(error => diagnosticLog(`input access: request failed: ${error}`));
  clearInterval(inputAccessTimer);
  inputAccessTimer = setInterval(() => { void closeInputAccessIfGranted(); }, 1000);
}

async function closeInputAccessIfGranted() {
  let granted = false;
  try { granted = await invoke("input_access"); } catch (error) { console.warn(error); }
  if (!granted) return false;
  closeInputAccessDialog();
  return true;
}

function closeInputAccessDialog() {
  clearInterval(inputAccessTimer); inputAccessTimer = null;
  if (!inputAccessDialog) return;
  inputAccessDialog = false;
  render();
}

async function checkInputAccess() {
  if (!IS_MAC || inputAccessChecked || changelogDialog || returnDialogOpen || settingsOpen) return;
  inputAccessChecked = true;
  await promptInputAccess();
}

// 배경을 눌러도, 키보드로도 닫히지 않고 아래 버튼으로만 닫힌다.
function inputAccessMarkup() {
  return `<div class="modal-backdrop" id="input-access-dialog"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="input-access-text"><p id="input-access-text">입력 모니터링 권한 허용이 필요합니다. 권한을 허용했으나\n이 팝업이 계속 표시된다면\n목록에서 Cloudroom을 제거한 뒤 다시 추가해주세요.</p><div><button class="modal-confirm" id="input-access-confirm">시스템 설정</button><button class="modal-cancel" id="input-access-later">나중에</button></div></section></div>`;
}

function bindInputAccessDialog() {
  document.querySelector("#input-access-confirm")?.addEventListener("click", async () => {
    if (await closeInputAccessIfGranted()) return;
    try {
      if (await invoke("request_input_access", { openSettings: true })) closeInputAccessDialog();
    } catch (error) { diagnosticLog(`input access: request failed: ${error}`); showToast("권한을 요청하지 못했어요."); }
  });
  document.querySelector("#input-access-later")?.addEventListener("click", closeInputAccessDialog);
}

function promptMarkup() {
  const p = promptState;
  return `<section class="setup-screen" aria-label="Cloudroom 설정">
    <div class="setup-card">
      ${p.heading ? `<h1>${escapeHtml(p.heading)}</h1>` : ""}
      ${p.label ? `<label for="setup-input">${escapeHtml(p.label)}</label>` : ""}
      <div class="setup-input-wrap${p.prefix ? " has-prefix" : ""}">${p.prefix ? `<span class="setup-prefix">${p.prefix}</span>` : ""}<input id="setup-input"${isLocked() ? " disabled" : ""} type="${p.password ? "password" : "text"}" maxlength="${p.maxLength}" value="${escapeHtml(p.value)}" placeholder="${escapeHtml(p.placeholder)}" autocomplete="${p.password ? "new-password" : "off"}">${p.password ? `<button type="button" id="setup-eye" class="setup-eye" aria-label="비밀번호 보기"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/><path class="slash" d="M4 4l16 16"/></svg></button>` : ""}<button id="setup-submit" aria-label="다음"${isLocked() ? " disabled" : ""} class="setup-submit ${p.valid && !isLocked() ? "active" : ""}"><svg viewBox="0 0 44 44" aria-hidden="true"><path d="M10 22h23M23 11l11 11-11 11"/></svg></button></div>
      <p class="setup-hint ${p.error || isLocked() ? "error" : ""}">${escapeHtml(isLocked() ? lockHint() : (p.error || p.hint))}</p>
      ${p.extra || p.cancelable ? `<div class="setup-actions">${p.cancelable ? '<button class="setup-extra" id="setup-back">← 돌아가기</button>' : ""}${p.extra ? `<span class="setup-right"><button class="setup-extra" id="setup-extra">${escapeHtml(p.extra)}</button>${p.extra2 ? `<button class="setup-extra primary" id="setup-extra2">${escapeHtml(p.extra2)}</button>` : ""}</span>` : ""}</div>` : ""}
      ${p.link ? `<button class="setup-link" id="setup-link">${escapeHtml(p.link)}</button>` : ""}
    </div>
  </section>`;
}

const promptDefinitions = {
  username: { heading: "", label: "ID", placeholder: "ID 입력", hint: "3~32자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.", maxLength: 32, link: "계정을 만들고 싶지 않아요." },
  password: { heading: "계정 생성", label: "비밀번호", placeholder: "비밀번호 입력", hint: "8~32자, 영문과 숫자를 포함해야 하며 특수문자도 사용할 수 있습니다.", maxLength: 32, password: true, link: "← ID 다시 입력" },
  passwordConfirm: { heading: "비밀번호 확인", label: "비밀번호", placeholder: "비밀번호 재입력", hint: "입력한 비밀번호를 한 번 더 입력해주세요.", maxLength: 32, password: true, link: "← 처음부터 다시" },
  login: { heading: "로그인", label: "비밀번호", placeholder: "비밀번호 입력", hint: "계정 비밀번호를 입력해주세요.", maxLength: 128, password: true, link: "← ID 다시 입력" },
  handle: { heading: "사용자명 설정", label: "사용자명", placeholder: "사용자명 입력", hint: "3~16자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.", maxLength: 16, prefix: "@" },
  nickname: { heading: "별명 설정", label: "별명", placeholder: "별명 입력", hint: "별명은 중복 설정 가능합니다.", maxLength: 512, extra: "무작위 설정" },
};

function isLocked() { return !!promptState?.lockUntil && promptState.lockUntil > Date.now(); }
function lockHint() {
  const seconds = Math.max(1, Math.ceil((promptState.lockUntil - Date.now()) / 1000));
  const label = seconds >= 3600 ? "1시간" : `${Math.ceil(seconds / 60)}분`;
  return `비밀번호를 너무 많이 틀렸습니다. ${label} 뒤 다시 시도해주세요.`;
}
function startLockTimer() {
  clearInterval(lockTimer);
  lockTimer = setInterval(() => {
    if (view !== "prompt" || !promptState?.lockUntil) { clearInterval(lockTimer); lockTimer = null; return; }
    if (!isLocked()) {
      clearInterval(lockTimer); lockTimer = null;
      promptState.lockUntil = 0; promptState.error = "";
      render(); document.querySelector("#setup-input")?.focus();
      return;
    }
    const hint = document.querySelector(".setup-hint");
    if (hint) hint.textContent = lockHint();
  }, 1000);
}

function showPrompt(step, value = "", error = "", cancelable = false) {
  clearInterval(lockTimer); lockTimer = null;
  promptFromSettings = false;
  const def = promptDefinitions[step];
  settingsOpen = false;
  promptState = { step, ...def, extra2: step === "nickname" && settings.handle ? "사용자명 사용" : "", value, error, cancelable, valid: promptValid(step, value) };
  view = "prompt";
  render();
  document.querySelector("#setup-input")?.focus();
}

function promptValid(step, value) {
  if (step === "username") return /^[a-z0-9_.]{3,32}$/.test(value);
  if (step === "password") return value.length >= 8 && value.length <= 32;
  if (step === "handle") return /^[a-z0-9_.]{3,16}$/.test(value);
  if (step === "passwordConfirm" || step === "login") return value.length > 0 && value.length <= 128;
  if (step === "nickname") return value.trim().length > 0 && Array.from(value.trim()).length <= 128 && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(value);
  return false;
}

function isNetworkError(error) {
  const text = String(error?.message || error);
  return !/^[a-z0-9_]+(\|.*)?$/.test(text) || /^http_5\d\d/.test(text);
}

async function callApi(method, path, body = null, token = settings.token) {
  try { return await invoke("api_request", { serverUrl: settings.serverUrl, method, path, token, body }); }
  catch (error) {
    if (isNetworkError(error)) diagnosticLog(`api: network error on ${method} ${path}: ${String(error?.message || error)}`);
    if (isNetworkError(error) && !offline) setTimeout(() => { if (!offline && view !== "session") showOffline(); }, 60);
    throw error;
  }
}

function updatePrompt() {
  const input = document.querySelector("#setup-input");
  if (!input) return;
  const p = promptState;
  if (p.step === "username") input.value = input.value.toLowerCase();
  if (p.step === "handle") input.value = input.value.toLowerCase().replace(/[^a-z0-9_.]/g, "");
  p.value = input.value;
  p.valid = promptValid(p.step, p.value);
  p.error = "";
  document.querySelector("#setup-submit").classList.toggle("active", p.valid && !isLocked());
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
  document.querySelector("#setup-back")?.addEventListener("click", () => {
    view = returnView();
    if (promptFromSettings) { promptFromSettings = false; settingsOpen = true; settingsTab = "account"; settingsScrollReset = true; }
    render();
  });
  document.querySelector("#setup-extra")?.addEventListener("click", () => {
    let nickname;
    do { nickname = `${adjectives[Math.floor(Math.random()*adjectives.length)]} ${animals[Math.floor(Math.random()*animals.length)]}`; } while (nickname === input.value && adjectives.length * animals.length > 1);
    input.value = nickname; updatePrompt(); input.focus();
  });
  document.querySelector("#setup-extra2")?.addEventListener("click", async () => {
    try { await saveNickname(""); } catch (error) { promptState.error = String(error?.message || error); render(); }
  });
  document.querySelector("#setup-link")?.addEventListener("click", () => {
    if (promptState.step === "username") { guestConfirmOpen = true; render(); }
    else showPrompt("username");
  });
  document.querySelector("#guest-confirm")?.addEventListener("click", () => {
    settings.seatReturns = []; clearResume();
    guestConfirmOpen = false; settings.username = null; settings.token = null; settings.isGuest = true; showPrompt("nickname");
  });
  document.querySelector("#guest-cancel")?.addEventListener("click", () => { guestConfirmOpen = false; render(); });
}

async function saveNickname(nickname) {
  if (settings.token) {
    try { await callApi("PUT", "api/nickname", { nickname }); }
    catch (error) { if (!String(error).includes("404") && !String(error).includes("405")) throw error; }
  }
  promptFromSettings = false; settings.nickname = nickname; await persist(); sendNick(); view = returnView(); render();
}

async function submitPrompt() {
  const input = document.querySelector("#setup-input");
  const value = input.value;
  if (isLocked() || !promptValid(promptState.step, value)) return;
  const step = promptState.step;
  const submit = document.querySelector("#setup-submit");
  submit.disabled = true;
  try {
    if (step === "username") {
      const result = await callApi("GET", `api/username?name=${encodeURIComponent(value)}`, null, null);
      if (!result.valid) throw new Error("ID 형식이 올바르지 않습니다.");
      pendingUsername = value;
      showPrompt(result.available ? "password" : "login");
    } else if (step === "password") {
      if (!/^[\x21-\x7e]+$/.test(value)) throw new Error("비밀번호에 사용할 수 없는 문자가 있어요.");
      if (!/[A-Za-z]/.test(value) || !/[0-9]/.test(value)) throw new Error("영문과 숫자를 포함해주세요.");
      pendingPassword = value; showPrompt("passwordConfirm");
    } else if (step === "passwordConfirm") {
      if (value !== pendingPassword) throw new Error("비밀번호가 일치하지 않아요.");
      const auth = await callApi("POST", "api/register", { username: pendingUsername, password: value }, null);
      settings.seatReturns = []; clearResume();
      settings.username = auth.username; settings.token = auth.token; settings.isGuest = false; settings.nickname = auth.nickname || ""; settings.handle = auth.handle || null; pendingPassword = "";
      await persist(); showPrompt("handle");
    } else if (step === "login") {
      const auth = await callApi("POST", "api/login", { username: pendingUsername, password: value }, null);
      settings.seatReturns = []; clearResume();
      settings.username = auth.username; settings.token = auth.token; settings.isGuest = false; settings.nickname = auth.nickname || ""; settings.handle = auth.handle || null;
      if (settings.nickname || settings.handle) await openHome(); else showPrompt("nickname");
    } else if (step === "handle") {
      const result = await callApi("GET", `api/handle?name=${encodeURIComponent(value)}`);
      if (!result.valid) throw new Error("invalid_handle");
      if (!result.available) throw new Error("handle_taken");
      const me = await callApi("PUT", "api/handle", { handle: value });
      settings.handle = me.handle || value; await persist();
      if (promptState.cancelable) { promptFromSettings = false; sendNick(); view = returnView(); render(); } else showPrompt("nickname");
    } else if (step === "nickname") {
      await saveNickname(value.trim());
    }
    await persist();
  } catch (error) {
    const raw = String(error?.message || error);
    const separator = raw.indexOf("|");
    const code = separator >= 0 ? raw.slice(0, separator) : raw;
    let extra = {};
    if (separator >= 0) { try { extra = JSON.parse(raw.slice(separator + 1)); } catch { extra = {}; } }
    if (step === "login" && code === "locked") {
      promptState.lockUntil = Date.now() + Number(extra.retryAfter || 180) * 1000;
      promptState.error = ""; promptState.value = "";
      render(); startLockTimer(); return;
    }
    const messages = { username_taken: "이미 사용 중인 ID입니다.", invalid_username: "ID 형식이 올바르지 않습니다.", invalid_password: "비밀번호는 8~32자의 영문, 숫자, 특수문자만 사용할 수 있어요.", weak_password: "영문과 숫자를 포함해주세요.", handle_taken: "사용할 수 없는 사용자명입니다.", invalid_handle: "사용자명 형식이 올바르지 않습니다.", invalid_credentials: "ID 또는 비밀번호가 올바르지 않습니다.", rate_limited: "요청이 너무 많습니다. 잠시 후 다시 시도해주세요.", unauthorized: "로그인이 만료되었어요. 다시 로그인해주세요." };
    promptState.error = step === "login" && code === "invalid_credentials" && extra.attempts ? `비밀번호가 올바르지 않습니다. (${extra.attempts}/${extra.max || 5})` : (messages[code] || code || "요청을 처리하지 못했습니다.");
    promptState.value = value; render(); document.querySelector("#setup-input")?.focus();
  } finally {
    document.querySelector("#setup-submit")?.removeAttribute("disabled");
  }
}

async function openHome() {
  await persist(); view = "home"; render();
}

// 세션 구름(과 그 안의 멤버 목록·채팅)을 아래로 내린 거리(px). style.css의 --session-cloud-dy와 같은 값이어야 한다.
const SESSION_CLOUD_DY = 33;
// 구름 안 화면의 구름. SVG 필터(블러)는 macOS WebKit에서 합성을 크게 늦추므로 쓰지 않고,
// 그림자는 구름 모양(원 4개와 사각형)과 같은 요소에 box-shadow를 줘서 구름 몸통 아래에 깐다.
const SESSION_CLOUD_SHAPES = [[292, 190, 169], [610, 160, 250], [860, 400, 185], [150, 405, 180]];
const sessionCloudSvg = `<div class="session-cloud-layer" aria-hidden="true"><div class="session-cloud-sky"></div>${SESSION_CLOUD_SHAPES.map(([cx, cy, r]) => `<i class="session-cloud-shadow round" style="left:${cx - r}px;top:${cy - r + SESSION_CLOUD_DY}px;width:${r * 2}px;height:${r * 2}px"></i>`).join("")}<i class="session-cloud-shadow" style="left:150px;top:${300 + SESSION_CLOUD_DY}px;width:710px;height:285px"></i><svg class="session-cloud" viewBox="0 0 951 692"><defs><linearGradient id="cloud-fill" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2="585"><stop offset="0" style="stop-color:var(--cloud-top)"/><stop offset=".42" style="stop-color:var(--cloud-mid)"/><stop offset=".8" style="stop-color:var(--cloud-low)"/><stop offset="1" style="stop-color:var(--cloud-foot)"/></linearGradient></defs><g transform="translate(0 ${SESSION_CLOUD_DY})" fill="url(#cloud-fill)"><circle cx="292" cy="190" r="169"/><circle cx="610" cy="160" r="250"/><circle cx="860" cy="400" r="185"/><circle cx="150" cy="405" r="180"/><rect x="150" y="300" width="710" height="285"/></g></svg></div>`;

// 입력 소리가 난 멤버의 indicator를 잠깐 켠다. (slot -> 꺼지는 시각)
const speakingUntil = new Map();
const speakingTimers = new Map();
const SPEAKING_MS = 160;
function isSpeaking(slot) { return (speakingUntil.get(slot) || 0) > Date.now(); }
function flashSpeaking(slot) {
  if (!Number.isInteger(slot) || slot < 0) return;
  const wasSpeaking = isSpeaking(slot);
  speakingUntil.set(slot, Date.now() + SPEAKING_MS);
  // 이미 켜져 있으면 DOM을 다시 찾거나 건드리지 않고 끄는 시각만 뒤로 미룬다.
  if (!wasSpeaking) document.querySelector(`.member[data-slot="${slot}"] .emoji-ring`)?.classList.add("on");
  clearTimeout(speakingTimers.get(slot));
  speakingTimers.set(slot, setTimeout(() => {
    speakingUntil.delete(slot);
    document.querySelector(`.member[data-slot="${slot}"] .emoji-ring`)?.classList.remove("on");
  }, SPEAKING_MS));
}
function clearSpeaking() {
  speakingTimers.forEach(timer => clearTimeout(timer));
  speakingTimers.clear(); speakingUntil.clear();
}

function memberMuteKey(member) { return member.cid || `slot-${member.slot}`; }
// 음소거는 사용자 음량 0%와 같다. (음소거 해제는 100%로 되돌린다)
function isMuted(member) { return !!member && member.slot !== mySlot && userVolume(member) === 0; }

function userVolume(member) {
  if (!member) return 100;
  const value = member.uid ? settings.userVolumes?.[member.uid] : sessionVolumes.get(memberMuteKey(member));
  return Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : 100;
}
function setUserVolume(member, value) {
  const volume = Math.max(0, Math.min(100, Math.round(value)));
  const before = isMuted(member);
  if (member.uid) {
    const next = { ...(settings.userVolumes || {}) };
    if (volume === 100) delete next[member.uid]; else next[member.uid] = volume;
    settings.userVolumes = next;
  } else if (volume === 100) sessionVolumes.delete(memberMuteKey(member));
  else sessionVolumes.set(memberMuteKey(member), volume);
  syncSoundState();
  if (isMuted(member) !== before) refreshMembers();
}

// 먼저 들어온 사람부터(1열 1번, 2열 1번, 1열 2번 ...) 보여준다. 슬롯은 재사용되므로 입장 순서(order)로 정렬한다.
// 오프라인 사용자는 목록의 맨 아래로 보낸다.
function orderedMembers() { return [...sessionMembers].sort((a, b) => !!a.offline - !!b.offline || (a.order ?? a.slot) - (b.order ?? b.slot)); }

function memberTip(member) {
  const parts = [];
  if (member.slot === roomHost) parts.push("이 구름의 호스트에요.");
  if (member.offline) parts.push("오프라인");
  return parts.length ? `<span class="tip">${parts.join(" · ")}</span>` : "";
}

const MEMBER_ROWS_CAP = 8;
let shownMembers = new Set();
// 멤버 목록의 세로 위치를 정하는 줄 수. 줄이 적으면 가운데에 모이고, 8줄부터는 위치가 고정된다.
function memberRows() { return Math.max(1, Math.min(MEMBER_ROWS_CAP, roomChat ? sessionMembers.length : Math.ceil(sessionMembers.length / 2))); }
function setMembersHtml(el) {
  const before = new Map([...el.querySelectorAll(".member")].map(row => [row.dataset.slot, row.offsetTop]));
  el.innerHTML = membersMarkup();
  // 순서가 바뀐 줄은 이전 위치에서 새 위치로 부드럽게 움직인다.
  if (typeof Element.prototype.animate === "function") {
    for (const row of el.querySelectorAll(".member:not(.entering)")) {
      const delta = before.has(row.dataset.slot) ? before.get(row.dataset.slot) - row.offsetTop : 0;
      if (delta) row.animate([{ transform: `translateY(${delta}px)` }, { transform: "none" }], { duration: 300, easing: "ease" });
    }
  }
  el.style.setProperty("--rows", memberRows());
}
function membersMarkup() {
  const ordered = orderedMembers();
  const entering = new Set(shownMembers.size ? ordered.filter(member => !shownMembers.has(memberMuteKey(member))) : []);
  shownMembers = new Set(ordered.map(memberMuteKey));
  return ordered.map(member => `<div class="member${member.offline ? " offline" : ""}${entering.has(member) ? " entering" : ""}${member.slot === mySlot ? " me" : ""}" data-slot="${member.slot}"><span class="emoji-ring${isSpeaking(member.slot) ? " on" : ""}">${emojiImg(isMuted(member) ? MUTED_EMOJI : (member.emoji || DEFAULT_EMOJI))}</span><span class="member-name">${escapeHtml(member.nick || "게스트")}</span>${memberTip(member)}</div>`).join("");
}

// 음소거 버튼의 스피커 아이콘. 소리 크기 단계에 따라 스피커 위치와 오른쪽 물결 수가 바뀌고, 음소거하면 물결이 사라지며 빗금이 그어진다.
const SPEAKER_BODY = "M2.6,9 H5.6 L10.3,5.1 C10.9,4.6 11.8,5 11.8,5.8 V18.2 C11.8,19 10.9,19.4 10.3,18.9 L5.6,15 H2.6 C2,15 1.5,14.5 1.5,13.9 V10.1 C1.5,9.5 2,9 2.6,9 Z";
const SPEAKER_WAVES = ["M14.6,9.2 C15.6,10.9 15.6,13.1 14.6,14.8", "M17.6,6.6 C19.8,9.9 19.8,14.1 17.6,17.4", "M21.3,4.2 C24.3,8.8 24.3,15.2 21.3,19.8"];
const SPEAKER_SLASH = "M3.2,4.6 L17,18.6";
const SPEAKER_SLASH_LEN = 21; // 빗금을 그리는 데 쓰는 점선 길이(획 두께 2.1의 10배)
const SPEAKER_MUTED_SHIFT = 2.5; // 음소거하면 스피커가 오른쪽으로 옮겨 가 물결 자리를 채운다.
const SPEAKER_LEVEL_SHIFT = [0, 3.05, 1.1, -1.4]; // 물결 수(0~3)에 따라 스피커와 물결을 가운데로 맞추는 이동량
const SPEAKER_EASE = "cubic-bezier(.65,.05,.36,1)";
const SPEAKER_EASE_OUT = "cubic-bezier(.215,.61,.355,1)";
let speakerLevel = -1; // 아이콘이 지금 보여 주는 단계. 음소거 중에는 음소거하기 직전 단계를 유지한다.
let speakerMuted = false;

const speakerLevelFor = volume => volume <= 0 ? 0 : volume < 34 ? 1 : volume < 67 ? 2 : 3;

function speakerParts(level, muted) {
  return {
    waves: [0, 1, 2].map(i => ((muted ? 0 : level) > i ? 1 : 0)),
    body: muted ? SPEAKER_MUTED_SHIFT : 0,
    group: muted ? 0 : SPEAKER_LEVEL_SHIFT[Math.min(3, Math.max(1, level))],
    slash: muted ? 0 : SPEAKER_SLASH_LEN,
    slashOpacity: muted ? 1 : 0,
  };
}

function speakerIconMarkup() {
  speakerMuted = !!settings.muteOthers;
  if (speakerLevel < 0 || !speakerMuted) speakerLevel = speakerLevelFor(settings.volume);
  const part = speakerParts(speakerLevel, speakerMuted);
  return `<svg class="speaker-icon" viewBox="0 0 24 24" aria-hidden="true"><g class="spk-group" style="transform:translateX(${part.group}px)"><g class="spk-body" style="transform:translateX(${part.body}px)"><path class="spk-fill" d="${SPEAKER_BODY}"/><path class="spk-line spk-slash" d="${SPEAKER_SLASH}" style="stroke-dasharray:${SPEAKER_SLASH_LEN};stroke-dashoffset:${part.slash};opacity:${part.slashOpacity}"/></g>${SPEAKER_WAVES.map((d, i) => `<path class="spk-line spk-wave" d="${d}" style="opacity:${part.waves[i]}"/>`).join("")}</g></svg>`;
}

// 소리 크기나 음소거가 바뀌면 아이콘을 다시 그리지 않고 움직여서 바꾼다.
function syncSpeakerIcon() {
  const icon = document.querySelector("#mute-others .speaker-icon");
  if (!icon) return;
  const muted = !!settings.muteOthers;
  const level = muted && speakerLevel >= 0 ? speakerLevel : speakerLevelFor(settings.volume);
  if (level === speakerLevel && muted === speakerMuted) return;
  const unmuting = speakerMuted && !muted;
  speakerLevel = level; speakerMuted = muted;
  const part = speakerParts(level, muted);
  const move = (el, transitions, styles) => {
    el.style.transition = transitions.map(([prop, ms, delay, ease = SPEAKER_EASE]) => `${prop} ${ms}ms ${ease} ${delay}ms`).join(",");
    Object.assign(el.style, styles);
  };
  icon.querySelectorAll(".spk-wave").forEach((wave, i) => {
    const on = part.waves[i];
    move(wave, [["opacity", 160, on ? (unmuting ? 160 : 0) + i * 60 : (2 - i) * 50]], { opacity: String(on) });
  });
  move(icon.querySelector(".spk-body"), [["transform", muted ? 200 : 260, 0]], { transform: `translateX(${part.body}px)` });
  move(icon.querySelector(".spk-group"), [["transform", 200, 0]], { transform: `translateX(${part.group}px)` });
  move(icon.querySelector(".spk-slash"), [["stroke-dashoffset", muted ? 140 : 250, 0, SPEAKER_EASE_OUT], ["opacity", muted ? 30 : 250, 0]], { strokeDashoffset: String(part.slash), opacity: String(part.slashOpacity) });
}

const muteLabel = () => settings.muteOthers ? "음소거 해제" : "음소거";

// 다른 사용자의 장치 소리만 끈다. 내 소리와 알림음은 그대로다.
function toggleMuteOthers() {
  settings.muteOthers = !settings.muteOthers;
  void persist();
  const button = document.querySelector("#mute-others");
  if (button) {
    const label = muteLabel();
    button.setAttribute("aria-pressed", String(!!settings.muteOthers));
    button.setAttribute("aria-label", label);
    const tip = button.querySelector(".tip");
    if (tip) tip.textContent = label;
  }
  // 음소거하면 다른 사용자의 말하는 중 표시를 숨기고 아바타를 작고 흑백으로 보여 준다.
  document.querySelector(".members")?.classList.toggle("mute-others", !!settings.muteOthers);
  syncSpeakerIcon();
  playSystemSound(settings.muteOthers ? "mute" : "unmute");
}

function setMutePopupOpen(open) {
  mutePopupOpen = open;
  document.querySelector("#mute-popup")?.classList.toggle("open", open);
  document.querySelector("#mute-others")?.setAttribute("aria-expanded", String(open));
  if (open) setOptionsOpen(false);
}

const leaveArrowSvg = `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M19 12H5M11 6l-6 6 6 6"/></svg>`;

function edgeFadesMarkup() { return `<div class="edge-fades" aria-hidden="true"><i class="fade-top"></i><i class="fade-bottom"></i></div>`; }

function formatClock(date) {
  const hours = date.getHours();
  const minutes = String(date.getMinutes()).padStart(2, "0");
  if (settings.use24h) return `${String(hours).padStart(2, "0")}:${minutes}`;
  return `${hours < 12 ? "오전" : "오후"} ${hours % 12 || 12}:${minutes}`;
}

function startOfDay(value) {
  const date = new Date(value);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

function formatChatTime(ms) {
  const date = new Date(ms);
  const clock = formatClock(date);
  const days = Math.round((startOfDay(Date.now()) - startOfDay(ms)) / 86400000);
  if (days <= 0) return clock;
  if (days === 1) return `어제 ${clock}`;
  if (days === 2) return `그저께 ${clock}`;
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day} ${clock}`;
}

const CHAT_URL = /https:\/\/[A-Za-z0-9][A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]*/g;

// 문장 부호가 링크 끝에 붙은 경우만 떼어 낸다. 닫는 괄호는 짝이 되는 여는 괄호가 링크 안에 있으면 링크의 일부로 둔다.
// (예: https://namu.wiki/w/%EC%86%8C%EB%82%98%ED%8B%B0%EB%84%A4(%EC%98%81%ED%99%94) 의 마지막 ")")
function trimUrlEnd(url) {
  const opener = { ")": "(", "]": "[" };
  while (url.length) {
    const end = url[url.length - 1];
    if (/[.,!?;:'*]/.test(end)) { url = url.slice(0, -1); continue; }
    if (opener[end] && url.split(end).length > url.split(opener[end]).length) { url = url.slice(0, -1); continue; }
    break;
  }
  return url;
}

function chatTextMarkup(text) {
  let out = "";
  let last = 0;
  for (const match of text.matchAll(CHAT_URL)) {
    const url = trimUrlEnd(match[0]);
    let valid = false;
    try { valid = new URL(url).protocol === "https:" && url.length > 8; } catch { valid = false; }
    if (!valid) continue;
    out += escapeHtml(text.slice(last, match.index));
    out += `<a class="chat-link" data-url="${escapeHtml(url)}">${escapeHtml(url)}</a>`;
    last = match.index + url.length;
  }
  return out + escapeHtml(text.slice(last));
}

function chatGrouped(entry, prev) {
  if (!prev || entry.unread) return false;
  if (prev.slot !== entry.slot || prev.cid !== entry.cid) return false;
  const gap = entry.time - prev.time;
  return gap >= 0 && gap <= CHAT_GROUP_MS && startOfDay(prev.time) === startOfDay(entry.time);
}

function chatMessageMarkup(entry, prev) {
  if (chatGrouped(entry, prev)) return `<div class="chat-msg cont"><p class="chat-text">${chatTextMarkup(entry.text)}</p></div>`;
  const divider = entry.unread ? `<div class="chat-unread" role="separator"><i></i><span>읽지 않은 메시지</span><i></i></div>` : "";
  return `${divider}<div class="chat-msg"><div class="chat-head">${emojiImg(entry.emoji || DEFAULT_EMOJI)}<b class="chat-nick" data-full="${escapeHtml(entry.nick || "게스트")}">${escapeHtml(entry.nick || "게스트")}</b><span class="chat-time">${formatChatTime(entry.time)}</span></div><p class="chat-text">${chatTextMarkup(entry.text)}</p></div>`;
}

// 채팅 기록 전체를 그리지 않고 최근 chatShown개만 그린다. 위로 스크롤하면 showOlderChat이 이전 기록을 더 그린다.
function chatListMarkup() {
  const start = Math.max(0, chatLog.length - chatShown);
  return chatLog.slice(start).map((entry, index) => chatMessageMarkup(entry, index ? chatLog[start + index - 1] : undefined)).join("");
}

function showOlderChat(body) {
  const list = body.querySelector(".chat-list");
  if (!list || chatShown >= chatLog.length) return;
  const height = body.scrollHeight;
  const top = body.scrollTop;
  chatShown = Math.min(chatLog.length, chatShown + CHAT_PAGE);
  list.innerHTML = chatListMarkup();
  fitChatNicks(list);
  setChatScroll(body, top + body.scrollHeight - height);
}

function fitChatNicks(root) {
  root?.querySelectorAll(".chat-nick").forEach(el => {
    const full = el.dataset.full ?? el.textContent;
    el.textContent = full;
    if (el.scrollWidth <= el.clientWidth + 0.5) return;
    const chars = Array.from(full);
    let low = 0;
    let high = chars.length - 1;
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      el.textContent = `${chars.slice(0, mid).join("").trimEnd()}..`;
      if (el.scrollWidth <= el.clientWidth + 0.5) low = mid; else high = mid - 1;
    }
    el.textContent = `${chars.slice(0, low).join("").trimEnd()}..`;
  });
}

function chatPanelMarkup() {
  return `<section class="chat-panel${chatDraft.trim() ? "" : " chat-empty"}${Date.now() < chatBlockedUntil ? " chat-cooldown" : ""}" id="chat-panel" style="--input-h:${CHAT_INPUT_MIN}px" aria-label="채팅">
    <div class="scroll-area chat-area" id="chat-area"><div class="scroll-body"><div class="chat-list">${chatListMarkup()}</div></div>${edgeFadesMarkup()}</div>
    <div class="chat-compose"><textarea class="chat-input" id="chat-input" rows="1" maxlength="200" autocomplete="off" spellcheck="false" placeholder="메시지 입력..." aria-label="메시지 입력"></textarea><div class="chat-scrollbar" id="chat-scrollbar" aria-hidden="true"><div class="chat-thumb"></div></div></div>
    <div class="chat-send-anchor" id="chat-send-anchor">
      <button class="chat-send" id="chat-send" type="button" aria-label="메시지 전송"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg></button>
      <div class="calm-bubble${calmOn ? " on" : ""}" id="calm-bubble" aria-live="polite"><span id="calm-text">${calmText()}</span><svg class="calm-tail" viewBox="0 0 36 36" aria-hidden="true"><path d="M0 0H32C28 10 27 22 31 34C17 27 15 18 10 12C7 6 3 3 0 0Z"/></svg></div>
    </div>
    <span class="link-tip" id="link-tip">링크 연결</span>
  </section>`;
}

// 채팅이 꺼져 있으면 1열·2열이 하나의 스크롤 영역이고, 켜지면 1열(멤버)과 2열(채팅)이 각각 스크롤된다.
function sessionMarkup() {
  return `${sessionCloudSvg}
    <div class="scroll-area members-area${roomChat ? " single" : ""}" id="members-area"><div class="scroll-body"><div class="members${settings.muteOthers ? " mute-others" : ""}" style="--rows:${memberRows()}">${membersMarkup()}</div></div>${edgeFadesMarkup()}</div>
    ${roomChat ? chatPanelMarkup() : ""}`;
}

// 영역 밖으로 잘리는 쪽에 설정 화면과 같은 그라데이션을 표시한다.
function updateEdgeFades(area) {
  const body = area?.querySelector(".scroll-body");
  const fades = area?.querySelector(".edge-fades");
  if (!body || !fades) return;
  const maxScroll = Math.max(0, body.scrollHeight - body.clientHeight);
  fades.classList.toggle("has-top-overflow", body.scrollTop > 1);
  fades.classList.toggle("has-bottom-overflow", body.scrollTop < maxScroll - 1);
}

function bindEdgeFades(area) {
  const body = area?.querySelector(".scroll-body");
  if (!body) return;
  const update = () => updateEdgeFades(area);
  body.addEventListener("scroll", update, { passive: true });
  if (typeof ResizeObserver !== "undefined") {
    const observer = new ResizeObserver(update);
    observer.observe(body);
    if (body.firstElementChild) observer.observe(body.firstElementChild);
  }
  update();
}

function chatScrollBody() { return document.querySelector("#chat-area .scroll-body"); }

function nearChatBottom(body) { return body.scrollHeight - body.scrollTop - body.clientHeight < 4; }

function setChatScroll(body, top) {
  chatSuppressUntil = performance.now() + 150;
  body.scrollTop = top;
  chatScrollState = { stick: nearChatBottom(body), top: body.scrollTop };
  updateEdgeFades(body.parentElement);
}

function isClientActive() { return document.visibilityState === "visible" && document.hasFocus(); }

function contentTop(body, el) {
  const bodyRect = body.getBoundingClientRect();
  const scale = body.clientHeight ? bodyRect.height / body.clientHeight : 1;
  return (el.getBoundingClientRect().top - bodyRect.top) / (scale || 1) + body.scrollTop;
}

function clearChatUnread() {
  if (!chatLog.some(entry => entry.unread)) return;
  if (!IS_MAC) void invoke("flash_taskbar", { on: false }).catch(() => {});
  void invoke("clear_chat_notifications").catch(() => {});
  chatLog.forEach(entry => { delete entry.unread; });
  const body = chatScrollBody();
  const marker = body?.querySelector(".chat-unread");
  if (!marker) return;
  const stick = nearChatBottom(body);
  marker.remove();
  if (stick) setChatScroll(body, body.scrollHeight);
}

function chatSeen() {
  const body = chatScrollBody();
  if (body && isClientActive() && nearChatBottom(body)) clearChatUnread();
}

function refreshChatList() {
  const body = chatScrollBody();
  const list = body?.querySelector(".chat-list");
  if (!list) return;
  const stick = nearChatBottom(body);
  const top = body.scrollTop;
  list.innerHTML = chatListMarkup();
  fitChatNicks(list);
  setChatScroll(body, stick ? body.scrollHeight : top);
}

// 이모지(SVG)를 알림 아이콘용 PNG 바이트로 바꾼다. 실패하면 아이콘 없이 알린다.
async function emojiPng(id) {
  try {
    // 크기 속성이 없는 SVG는 캔버스에 그려지지 않을 수 있어 크기를 넣은 사본으로 불러온다.
    // 직접 만든 이모지처럼 크기 속성이 이미 있는 SVG도 있으므로 기존 값은 지우고 정사각형 크기로 맞춘다(그림은 비율을 유지한다).
    const svg = (await (await fetch(emojiSrc(id))).text()).replace(/<svg\b[^>]*>/, tag => tag.replace(/\s(?:width|height)=("[^"]*"|'[^']*')/g, "").replace("<svg", '<svg width="128" height="128"'));
    const image = new Image();
    image.src = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
    await image.decode();
    URL.revokeObjectURL(image.src);
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 128;
    canvas.getContext("2d").drawImage(image, 0, 0, 128, 128);
    const blob = await new Promise(resolve => canvas.toBlob(resolve, "image/png"));
    return blob ? Array.from(new Uint8Array(await blob.arrayBuffer())) : null;
  } catch { return null; }
}

function notifyChat(entry) {
  if (settings.chatTrayNotify === false) return;
  const sender = sessionMembers.find(member => member.slot === entry.slot);
  if (sender && isMuted(sender)) return;
  void invoke("show_chat_notification", { title: entry.nick || sender?.handle || "게스트", body: entry.text, emoji: entry.emoji || DEFAULT_EMOJI }).catch(() => {});
}

// 창이 숨겨진 동안에는 Rust가 직접 알림을 띄우므로, "메시지 수신 시" 설정과 알림 아이콘을 Rust에 미리 알려 둔다.
function syncChatAlerts() {
  void invoke("set_chat_alerts", { tray: settings.chatTrayNotify !== false, flash: settings.chatTaskbarFlash !== false }).catch(() => {});
}

// 프로필 이모지를 알림 아이콘용 PNG로 만들어 저장한다. 이미 저장된 것은 건너뛰고, 화면이 버벅이지 않게 하나씩 만든다.
async function ensureChatIcons() {
  try {
    const missing = await invoke("missing_chat_icons", { ids: [...new Set([DEFAULT_EMOJI, ...emojiIds])] });
    for (const id of missing) {
      const png = await emojiPng(id);
      if (png) await invoke("save_chat_icon", { id, png });
      await new Promise(resolve => setTimeout(resolve, 20));
    }
  } catch (error) { console.error(error); }
}

function receiveChat(message, notified = false, toasted = false) {
  const entry = { slot: message.slot, cid: message.cid, nick: String(message.nick || ""), emoji: message.emoji, text: String(message.text || ""), time: Number(message.time) || Date.now() };
  if (!entry.text) return;
  const mine = entry.slot === mySlot;
  if (!mine && !notified) {
    const sender = sessionMembers.find(member => member.slot === entry.slot);
    if (!sender || !isMuted(sender)) playNotification("cloud_chat");
  }
  const inactive = !isClientActive();
  // toasted: 창이 숨겨진 동안 Rust가 이미 알림을 띄웠다. 읽을 때까지 알림이 남으므로 "읽지 않은 메시지"로 표시해 두어야 읽었을 때 지울 수 있다.
  if ((inactive || toasted) && !mine && !chatLog.some(item => item.unread)) {
    entry.unread = true;
    if (inactive && !toasted && !IS_MAC && settings.chatTaskbarFlash !== false) void invoke("flash_taskbar", { on: true }).catch(() => {});
  }
  if (inactive && !mine && !toasted) notifyChat(entry);
  const prev = chatLog[chatLog.length - 1];
  chatLog.push(entry);
  chatShown++;
  const overflow = chatLog.length > CHAT_LOG_MAX;
  if (overflow) chatLog.shift();
  const body = chatScrollBody();
  const list = body?.querySelector(".chat-list");
  if (!list || view !== "session") return;
  const wasAtBottom = nearChatBottom(body);
  if (overflow) list.innerHTML = chatListMarkup(); else list.insertAdjacentHTML("beforeend", chatMessageMarkup(entry, prev));
  fitChatNicks(list);
  if (mine) { setChatScroll(body, body.scrollHeight); return; }
  if (!wasAtBottom) { updateEdgeFades(body.parentElement); return; }
  const marker = inactive ? list.querySelector(".chat-unread") : null;
  if (!marker) { setChatScroll(body, body.scrollHeight); return; }
  const bottom = body.scrollHeight - body.clientHeight;
  const limit = contentTop(body, marker) - body.clientHeight * UNREAD_MARKER_RATIO;
  setChatScroll(body, Math.min(bottom, Math.max(body.scrollTop, limit)));
}

// 채팅 기록은 Rust가 소켓에서 받는 대로 cache 파일에 남기고, 구름에 들어올 때 입장 응답(joined)에 실어 보낸다(history).
// 화면은 그 기록으로 시작해 이후 채팅만 이어 붙인다.
function restoreChat(code, history) {
  chatLog = Array.isArray(history) ? history.map(entry => { const copy = { ...entry }; delete copy.unread; return copy; }) : [];
  chatScrollState = { stick: true, top: 0 };
  chatShown = CHAT_PAGE;
}

function clearChatCache() {
  void invoke("clear_chat_cache").catch(() => {});
}

// 예전 버전이 WebView 저장소(localStorage)에 남긴 채팅 기록 중 보관 시간이 남은 것을 Rust의 cache 파일로 옮기고, 예전 항목은 지운다.
function migrateLegacyChatCache() {
  let legacy = null;
  try { legacy = localStorage.getItem(CHAT_CACHE_KEY); } catch { }
  if (!legacy) return;
  invoke("import_chat_cache", { cache: legacy })
    .then(() => { try { localStorage.removeItem(CHAT_CACHE_KEY); } catch { } })
    .catch(error => diagnosticLog(`chatCache: import failed: ${error}`));
}

// "링크 연결" 안내는 링크의 맨 위(여러 줄이면 전체 상자의 위) 가운데에만 띄운다. 커서를 따라 움직이지 않는다.
let linkTipFor = null;
function showLinkTip(link) {
  if (linkTipFor === link) return;
  const panel = document.querySelector("#chat-panel");
  const tip = document.querySelector("#link-tip");
  if (!panel || !tip) return;
  const panelRect = panel.getBoundingClientRect();
  const scale = panelRect.width / panel.offsetWidth || 1;
  const rect = link.getBoundingClientRect();
  const width = tip.offsetWidth;
  const height = tip.offsetHeight;
  const left = Math.max(4, Math.min((rect.left + rect.width / 2 - panelRect.left) / scale - width / 2, panel.offsetWidth - width - 4));
  let top = (rect.top - panelRect.top) / scale - height - 6;
  if (top < 4) top = (rect.bottom - panelRect.top) / scale + 6;
  tip.style.left = `${left}px`;
  tip.style.top = `${top}px`;
  tip.classList.add("visible");
  linkTipFor = link;
}

function hideLinkTip() { document.querySelector("#link-tip")?.classList.remove("visible"); linkTipFor = null; }

function bindChatLinks(body) {
  body.addEventListener("mouseover", event => {
    const link = event.target.closest?.(".chat-link");
    if (link) showLinkTip(link);
  });
  body.addEventListener("mousemove", event => {
    const link = event.target.closest?.(".chat-link");
    if (link) showLinkTip(link); else hideLinkTip();
  });
  body.addEventListener("mouseleave", hideLinkTip);
  body.addEventListener("scroll", hideLinkTip, { passive: true });
  body.addEventListener("click", event => {
    const link = event.target.closest?.(".chat-link");
    if (!link) return;
    event.preventDefault();
    void invoke("open_external_url", { url: link.dataset.url }).catch(() => showToast("링크를 열지 못했어요."));
  });
}

function autosizeChatInput(input) {
  const panel = input.closest(".chat-panel");
  if (!panel) return;
  const body = chatScrollBody();
  const stick = body ? nearChatBottom(body) : false;
  // 1줄 상태(버튼이 입력칸 안에 있어 글자 폭이 좁은 상태)에서 2줄 이상이 되는지로 모드를 정한다.
  // 모드를 현재 상태가 아니라 이 측정으로만 정하므로 폭이 바뀌어도 왔다 갔다 하지 않는다.
  panel.classList.remove("multi");
  panel.style.setProperty("--input-h", `${CHAT_INPUT_MIN}px`);
  const multi = input.scrollHeight > CHAT_INPUT_MIN;
  // 2줄 이상이면 버튼이 입력칸 아래 바깥으로 나가고(입력칸 위치는 그대로), 글자는 입력칸 전체 폭을 쓴다.
  panel.classList.toggle("multi", multi);
  const height = multi ? Math.min(CHAT_INPUT_MAX, Math.max(CHAT_INPUT_MIN, input.scrollHeight)) : CHAT_INPUT_MIN;
  panel.style.setProperty("--input-h", `${height}px`);
  panel.classList.toggle("chat-empty", !input.value.trim());
  if (body && stick) setChatScroll(body, body.scrollHeight);
  else if (body) updateEdgeFades(body.parentElement);
  chatInputScroll?.();
}

window.addEventListener("focus", () => setTimeout(() => { if (isClientActive()) chatSeen(); }, 1500));
document.addEventListener("visibilitychange", () => { if (isClientActive()) setTimeout(chatSeen, 1500); });

function chatDialogMarkup() {
  const message = "이 구름에서 채팅 기능을 활성화하려 합니다.\n서버는 채팅 기록을 기록하지 않습니다.\n채팅 기능 활성화 후 5분이 지나면\n다시 비활성화 할 수 없습니다.";
  return `<div class="modal-backdrop" id="chat-dialog"><section class="modal-card wide" role="dialog" aria-modal="true" aria-labelledby="chat-dialog-text"><p id="chat-dialog-text">${escapeHtml(message)}</p><div><button class="modal-confirm" id="chat-confirm">활성화</button><button class="modal-cancel" id="chat-cancel">취소</button></div></section></div>`;
}

function bindChatDialog() {
  document.querySelector("#chat-confirm")?.addEventListener("click", () => {
    chatDialogOpen = false;
    noticeAnswered("chat");
    render();
    sendChatEnabled(true);
  });
  document.querySelector("#chat-cancel")?.addEventListener("click", () => { chatDialogOpen = false; noticeAnswered("chat"); render(); });
}

// 토글의 click에서 기본 동작을 막으면 체크 상태가 클릭 처리가 끝날 때 되돌려진다. 그 사이에 화면을 다시 그리면
// 스타일이 한 번 계산되어 토글이 움찔하므로, 클릭 처리가 끝난 뒤에 안내 팝업을 연다.
function openNoticeDialog(open) {
  setTimeout(() => { open(); render(); });
}

function sendChatEnabled(on) {
  void invoke("send_session_text", { text: JSON.stringify({ t: on ? "chat_enable" : "chat_disable" }) }).catch(() => showToast(on ? "채팅을 활성화하지 못했어요." : "채팅을 비활성화하지 못했어요."));
}

function publicDialogMarkup() {
  const message = "이 구름을 공개 구름으로 전환합니다.\n메인 메뉴에서 누구나 이 구름에\n코드 없이 참여할 수 있습니다.";
  return `<div class="modal-backdrop" id="public-dialog"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="public-dialog-text"><p id="public-dialog-text">${escapeHtml(message)}</p><div><button class="modal-confirm" id="public-confirm">전환</button><button class="modal-cancel" id="public-cancel">취소</button></div></section></div>`;
}

function bindPublicDialog() {
  document.querySelector("#public-confirm")?.addEventListener("click", () => {
    publicDialogOpen = false;
    noticeAnswered("public");
    render();
    setRoomPublic(true);
  });
  document.querySelector("#public-cancel")?.addEventListener("click", () => { publicDialogOpen = false; noticeAnswered("public"); render(); });
}

// 공개 구름·채팅 안내는 각각 한 번만 보여 준다. 둘 중 처음 답한 뒤에 기본값 고정 안내를 한 번 더 보여 준다.
function noticeAnswered(name) {
  markNoticeSeen(name);
  if (!noticeSeen("pinTip")) { markNoticeSeen("pinTip"); pinTipOpen = true; }
}

function pinTipMarkup() {
  return `<div class="modal-backdrop" id="pin-tip"><section class="modal-card" role="dialog" aria-modal="true" aria-labelledby="pin-tip-text"><p id="pin-tip-text">공개 구름 및 채팅 토글 스위치를\n우클릭하여 구름을 띄울 때\n기본값으로 고정할 수 있습니다.</p><div><button class="modal-confirm" id="pin-tip-ok">확인</button></div></section></div>`;
}

function bindPinTip() {
  document.querySelector("#pin-tip-ok")?.addEventListener("click", () => { pinTipOpen = false; render(); });
}

function setRoomPublic(on) {
  roomPublic = on;
  // 클릭 기본 동작을 막은 뒤 같은 이벤트 안에서 바꾼 checked는 되돌려지므로 다음 틱에 반영한다.
  setTimeout(() => { const toggle = document.querySelector("#public-toggle"); if (toggle) toggle.checked = roomPublic; });
  void invoke("send_session_text", { text: JSON.stringify({ t: "visibility", public: on }) }).catch(() => {
    roomPublic = !on;
    const current = document.querySelector("#public-toggle");
    if (current) current.checked = roomPublic;
    showToast("공개 설정을 바꾸지 못했어요.");
  });
}

const PIN_KEYS = { public: "pinPublic", chat: "pinChat" };
const PIN_TIP_BLOCKED = "우클릭하여 기본값 고정 해제 후\n조작할 수 있습니다.";
const CHAT_TIP_LOCKED = "이 구름에서는 이제 채팅을\n비활성화 할 수 없습니다.";
function switchTipText(kind) {
  if (kind === "chat" && roomHost === mySlot && chatLocked()) return CHAT_TIP_LOCKED;
  return settings[PIN_KEYS[kind]] ? "우클릭해 기본값 고정을 해제합니다." : "우클릭해 활성화 상태를\n기본값으로 고정합니다.";
}

function refreshSwitchTips() {
  for (const kind of Object.keys(PIN_KEYS)) {
    const tip = document.querySelector(`#${kind}-row .pin-tip`);
    if (tip && !tip.dataset.blocked) tip.textContent = switchTipText(kind);
  }
}

// 조작할 수 없는 상태(기본값 고정, 채팅 비활성화 불가)에서 토글을 누르면 안내를 보여 주고, 계속 누르면 안내가 흔들린다.
function blockSwitch(kind, message) {
  const tip = document.querySelector(`#${kind}-row .pin-tip`);
  if (!tip) return;
  tip.dataset.blocked = "1";
  tip.textContent = message;
  tip.classList.remove("shake");
  void tip.offsetWidth;
  tip.classList.add("shake");
}

// 우클릭으로 고정하면 구름을 새로 띄울 때 이 설정이 켜진 채로 만들어진다. 호스트가 아니어도 고정할 수 있다.
function togglePin(kind) {
  const key = PIN_KEYS[kind];
  // 꺼진 상태가 기본값이라서 꺼져 있을 때는 고정할 수 없다. (이미 고정된 것을 해제하는 것은 가능)
  if (!settings[key] && !(kind === "public" ? roomPublic : roomChat)) return;
  settings[key] = !settings[key];
  void persist();
  const row = document.querySelector(`#${kind}-row`);
  row?.querySelector(".switch")?.classList.toggle("pinned", settings[key]);
  refreshSwitchTips();
}

function chatLocked() { return roomChat && Date.now() >= chatLockAt; }

function scheduleChatLock() {
  clearTimeout(chatLockTimer);
  if (roomChat && chatLockAt > Date.now()) chatLockTimer = setTimeout(() => { if (view === "session") updateSessionView(); }, chatLockAt - Date.now() + 50);
}

// 떠나기/더보기 버튼과 옵션 팝업은 설정 물방울처럼 창 크기에 맞춰 화면 모서리에 고정한다. (stage 밖에 그린다)
function sessionControlsMarkup() {
  const isHost = roomHost === mySlot;
  return `<button class="session-fab leave-cloud" id="leave-room" aria-label="구름에서 떠나기">${leaveArrowSvg}<span class="tip">구름에서 떠나기</span></button>
    <div class="session-options${optionsOpen ? " open" : ""}" id="session-options">
      <div class="option-row"><span>구름 코드</span><span class="code-wrap"><button class="code-copy" id="copy-code">${escapeHtml(roomCode)}</button><span class="tip hint">클릭해 복사</span></span></div>
      <div class="option-divider" role="separator"></div>
      <div class="option-row${isHost ? "" : " locked"}" id="public-row"><span>공개 구름</span><label class="switch${isHost ? "" : " disabled"}${settings.pinPublic ? " pinned" : ""}" data-pin="public"><input type="checkbox" id="public-toggle" ${roomPublic ? "checked" : ""} ${isHost ? "" : "disabled"}><span class="tip pin-tip">${switchTipText("public")}</span></label><span class="tip host-tip">호스트만 조작할 수 있습니다.</span></div>
      <div class="option-row${isHost ? "" : " locked"}" id="chat-row"><span>채팅</span><label class="switch${isHost && !chatLocked() ? "" : " disabled"}${settings.pinChat ? " pinned" : ""}" data-pin="chat"><input type="checkbox" id="chat-toggle" ${roomChat ? "checked" : ""} ${isHost ? "" : "disabled"}><span class="tip pin-tip">${switchTipText("chat")}</span></label><span class="tip host-tip">호스트만 조작할 수 있습니다.</span></div>
    </div>
    <div class="mute-popup${mutePopupOpen ? " open" : ""}" id="mute-popup"><output id="mute-volume-value">${settings.volume}%</output><input class="volume-slider mute-slider" id="mute-volume" style="--percent:${settings.volume}%" type="range" min="0" max="100" value="${settings.volume}" aria-label="스피커 음량"></div>
    <button class="session-fab mute-button" id="mute-others" aria-label="${muteLabel()}" aria-pressed="${!!settings.muteOthers}" aria-expanded="${mutePopupOpen}">${speakerIconMarkup()}<span class="tip">${muteLabel()}</span></button>
    <button class="session-fab more-button" id="more-options" aria-label="더보기" aria-expanded="${optionsOpen}"><i></i><i></i><i></i><span class="tip">더보기</span></button>
`;
}

// 멤버/호스트/공개 상태가 바뀌었을 때 화면 전체를 다시 그리지 않고 필요한 부분만 갱신한다.
// (전체를 다시 그리면 토글 애니메이션과 옵션 팝업이 끊겨 보인다.)
function updateSessionView() {
  const membersEl = document.querySelector(".members");
  const toggle = document.querySelector("#public-toggle");
  const chatToggle = document.querySelector("#chat-toggle");
  if (!membersEl || !toggle || !chatToggle) return false;
  if (!!document.querySelector("#chat-panel") !== roomChat) return false; // 레이아웃이 바뀌면 전체를 다시 그린다.
  setMembersHtml(membersEl);
  syncSessionOptions();
  updateEdgeFades(document.querySelector("#members-area"));
  return true;
}

// 더보기 옵션 팝업을 지금 상태에 맞춘다.
function syncSessionOptions() {
  const toggle = document.querySelector("#public-toggle");
  const chatToggle = document.querySelector("#chat-toggle");
  if (!toggle || !chatToggle) return;
  const isHost = roomHost === mySlot;
  const code = document.querySelector("#copy-code");
  if (code && code.textContent !== roomCode) code.textContent = roomCode;
  toggle.checked = roomPublic;
  toggle.disabled = !isHost;
  toggle.closest(".switch")?.classList.toggle("disabled", !isHost);
  document.querySelector("#public-row")?.classList.toggle("locked", !isHost);
  document.querySelector("#chat-row")?.classList.toggle("locked", !isHost);
  const chatDisabled = !isHost || chatLocked();
  chatToggle.checked = roomChat;
  chatToggle.disabled = !isHost;
  chatToggle.closest(".switch")?.classList.toggle("disabled", chatDisabled);
  for (const [kind, pinKey] of Object.entries(PIN_KEYS)) document.querySelector(`#${kind}-row .switch`)?.classList.toggle("pinned", !!settings[pinKey]);
  refreshSwitchTips();
}

function formatDate(seconds) {
  const date = new Date(seconds * 1000);
  return `${date.getFullYear()}.${String(date.getMonth() + 1).padStart(2, "0")}.${String(date.getDate()).padStart(2, "0")}`;
}

function formatStay(seconds) {
  let minutes = Math.max(0, Math.floor(seconds / 60));
  const years = Math.floor(minutes / 525600); minutes %= 525600;
  const months = Math.floor(minutes / 43200); minutes %= 43200;
  const hours = Math.floor(minutes / 60); minutes %= 60;
  const parts = [years && `${years}년`, months && `${months}개월`, hours && `${hours}시간`, minutes && `${minutes}분`].filter(Boolean);
  return parts.length ? parts.join(" ") : "1분 미만";
}

// 개발 빌드에서는 입력한 횟수 옆에 최근 10초 동안 입력한 횟수를 붙여 입력 속도를 보여 준다. 소리 이벤트를 받을 때마다 사용자별로 시각을 모은다.
const INPUT_RATE_WINDOW_MS = 10000;
const recentInputs = new Map(); // slot -> 최근 입력 시각 목록
function recordRecentInput(slot) {
  if (!buildHash) return;
  const now = Date.now();
  const times = recentInputs.get(slot) || [];
  times.push(now);
  while (times.length && now - times[0] > INPUT_RATE_WINDOW_MS) times.shift();
  recentInputs.set(slot, times);
}
function inputCountText(data) {
  const total = `${Number(data.events || 0).toLocaleString("ko-KR")}회`;
  if (!buildHash) return total;
  const now = Date.now();
  const recent = (recentInputs.get(data.slot) || []).filter(time => now - time <= INPUT_RATE_WINDOW_MS).length;
  return `${total} / ${recent}회`;
}

function profileDialogMarkup() {
  const data = profileData;
  const nick = String(data.nick || "게스트");
  const handle = data.handle;
  const names = handle && nick === `@${handle}`
    ? `<b class="profile-nick big">${escapeHtml(nick)}</b>`
    : handle
      ? `<b class="profile-nick">${escapeHtml(nick)}</b><span class="profile-handle">@${escapeHtml(handle)}</span>`
      : `<b class="profile-nick big">${escapeHtml(nick)}</b>`;
  const rows = [];
  if (data.created) rows.push(["가입 시기:", formatDate(data.created)]);
  rows.push(["이 구름에서 머무른 시간:", formatStay(Number(data.stayed) || 0), "stayed"]);
  rows.push(["이 구름에서 입력한 횟수:", inputCountText(data), "events"]);
  const mine = data.slot === mySlot;
  const icon = mine
    ? `<button class="profile-emoji" id="profile-pick-emoji" type="button" aria-label="아이콘 변경">${emojiImg(data.emoji || DEFAULT_EMOJI)}<span class="tip">아이콘 변경</span></button>`
    : `<span class="profile-emoji static">${emojiImg(data.emoji || DEFAULT_EMOJI)}</span>`;
  return `<div class="modal-backdrop" id="profile-dialog"><section class="modal-card profile-card" role="dialog" aria-modal="true"><header class="profile-head">${icon}<span class="profile-names">${names}</span></header><ul class="profile-stats">${rows.map(([label, value, key]) => `<li${key ? ` data-stat="${key}"` : ""}><span>${label}</span> ${escapeHtml(value)}</li>`).join("")}</ul></section></div>`;
}

let profileRefreshTimer = null;

function startProfileRefresh() {
  clearInterval(profileRefreshTimer);
  profileRefreshTimer = setInterval(() => {
    if (!profileData || view !== "session") { clearInterval(profileRefreshTimer); profileRefreshTimer = null; return; }
    if (document.hidden) return;
    void invoke("send_session_text", { text: JSON.stringify({ t: "profile", slot: profileData.slot }) }).catch(() => {});
  }, 1000);
}

function updateProfileStats() {
  const data = profileData;
  const set = (key, value) => {
    const node = document.querySelector(`#profile-dialog [data-stat="${key}"]`)?.lastChild;
    if (node && node.nodeValue !== ` ${value}`) node.nodeValue = ` ${value}`;
  };
  set("stayed", formatStay(Number(data.stayed) || 0));
  set("events", inputCountText(data));
}

function bindProfileDialog() {
  document.querySelector("#profile-pick-emoji")?.addEventListener("click", () => { profileEmojiPicker = true; render(); });
  document.querySelector("#profile-dialog")?.addEventListener("click", event => {
    if (event.target.id === "profile-dialog") { profileData = null; render(); }
  });
}

const pad2 = value => String(value).padStart(2, "0");

function formatDateTime(seconds) {
  const date = new Date(seconds * 1000);
  return `${date.getFullYear()}.${pad2(date.getMonth() + 1)}.${pad2(date.getDate())} ${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`;
}

function formatElapsed(seconds) {
  const total = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(total / 3600), minutes = Math.floor(total % 3600 / 60), rest = total % 60;
  return [hours ? `${hours}시간` : "", hours || minutes ? `${minutes}분` : "", `${rest}초`].filter(Boolean).join(" ");
}

// 커밋 해시에 커서를 올리면 몇 분 몇 초 전에 빌드했는지와 빌드한 시각을 보여 준다. (커서를 올린 순간의 시간으로 표시하고 실시간으로 바꾸지 않는다)
function bindBuildHashTip() {
  document.querySelector("#devtools-btn")?.addEventListener("click", () => { void invoke("open_devtools").catch(error => console.error(error)); });
  bindBuildTip(document.querySelector("#build-hash"));
}

function bindBuildTip(hash) {
  const tip = hash?.querySelector(".tip");
  if (!hash || !tip) return;
  hash.addEventListener("pointerenter", () => {
    const lines = [];
    if (buildInfo?.builtAt) lines.push(`${formatElapsed(Date.now() / 1000 - buildInfo.builtAt)} 전 빌드`);
    if (buildInfo?.builtAt) lines.push(formatDateTime(buildInfo.builtAt));
    tip.textContent = lines.join("\n");
  });
}

// 개발 빌드에서는 모든 화면의 좌측 상단에 "개발 빌드"와 커밋 해시를 보여 준다. 커서를 올리면 설정 화면의 해시와 같은 팝업이 뜬다.
function mountDevBadge() {
  if (!buildHash || document.querySelector("#dev-badge")) return;
  document.body.insertAdjacentHTML("beforeend", `<span class="dev-badge" id="dev-badge">개발 빌드 ${escapeHtml(buildHash)}<span class="tip"></span></span>`);
  bindBuildTip(document.querySelector("#dev-badge"));
}

function leaveDialogMarkup() {
  const othersRemain = sessionMembers.some(member => member.slot !== mySlot);
  const delegates = roomHost === mySlot && othersRemain;
  const message = delegates ? "이 구름에서 떠날까요?\n호스트를 무작위로 다른 사람에게 위임합니다." : "이 구름에서 떠날까요?";
  return `<div class="modal-backdrop" id="leave-dialog"><section class="modal-card${delegates ? " wide" : ""}" role="dialog" aria-modal="true" aria-labelledby="leave-title"><p id="leave-title">${escapeHtml(message)}</p><div><button class="modal-confirm" id="leave-confirm">떠나기</button><button class="modal-cancel" id="leave-cancel">취소</button></div></section></div>`;
}

function bindLeaveDialog() {
  document.querySelector("#leave-confirm")?.addEventListener("click", () => { leaveDialogOpen = false; leaveSession(true); });
  document.querySelector("#leave-cancel")?.addEventListener("click", () => { leaveDialogOpen = false; render(); });
}

function settingsMarkup() {
  const tabs = [["sound", "소리", 309.5], ["display", "디스플레이", 355.5], ["notify", "알림", 401.5], ["system", "시스템", 447.5], ["account", "계정", 493.5]];
  return `<div class="settings-overlay" id="settings-overlay">
    <svg class="settings-cloud" viewBox="0 0 496 330" preserveAspectRatio="none" aria-hidden="true"><path d="${cloudPath}" transform="translate(496 0) scale(-1 1)"/></svg>
    <nav class="settings-tabs">${tabs.map(([id, name, y]) => `<button data-tab="${id}" class="${settingsTab === id ? "active" : ""}" style="top:${y}px">${name}</button>`).join("")}</nav>
    <div class="settings-content"><div class="settings-inner">${settingsContent()}</div></div>
    ${emojiPickerOpen ? emojiPickerMarkup() : ""}
    <div class="settings-fades" aria-hidden="true"><i class="fade-top"></i><i class="fade-bottom"></i></div>
    <div class="settings-scrollbar" id="settings-scrollbar" aria-hidden="true"><div class="settings-scroll-thumb"></div></div>
    ${buildHash ? '<button class="devtools-btn" id="devtools-btn" type="button">개발자 도구</button>' : ""}
    ${buildHash ? `<span class="build-hash" id="build-hash">${escapeHtml(buildHash)}<span class="tip"></span></span>` : ""}
    <button class="version" id="version-btn" type="button">${escapeHtml(appVersion)}<span class="tip">변경사항 확인</span></button>
  </div>`;
}

// 채팅 메시지 크기 설정 아래에 보이는 예시. 실제 채팅과 같은 마크업과 글자 크기를 쓰므로 슬라이더를 움직이면 --chat-zoom을 따라 함께 바뀐다.
function chatSampleMarkup() {
  const time = Date.now();
  const base = { slot: 0, cid: "chat-sample", nick: displayName(), emoji: settings.emoji || DEFAULT_EMOJI, time };
  const entries = [{ ...base, text: "채팅 메시지는 이런 크기로 보여요..." }];
  return `<div class="chat-sample" aria-hidden="true"><div class="chat-sample-zoom"><div class="chat-list">${entries.map((entry, index) => chatMessageMarkup(entry, entries[index - 1])).join("")}</div></div></div>`;
}

function settingsContent() {
  if (settingsTab === "display") {
    const dropdown = (key, label, top, value, ids) => `<div class="volume-label" style="top:${top + 5}px">${label}</div>
    <div class="dropdown" data-dd="${key}" style="top:${top - 1}px">
      <button type="button" class="dd-button" aria-haspopup="listbox" aria-label="${label} 선택"><span>${escapeHtml(themeName(value))}</span></button>
      <ul class="dd-list" role="listbox">${ids.map(id => `<li role="option" data-value="${id}" class="${id === value ? "selected" : ""}">${themeName(id)}</li>`).join("")}</ul>
    </div>`;
    const sync = !!settings.systemTheme;
    // 시스템 연동은 맨 위에 두고, 끄면 일반 테마, 켜면 라이트/다크 테마가 그 아래에 나타난다.
    const rowStep = 52;
    const themeRows = sync
      ? `${dropdown("lightTheme", "라이트 테마", ROW_TOP + rowStep, pickTheme(settings.lightTheme, LIGHT_THEMES, "cloudroom"), LIGHT_THEMES)}
    ${dropdown("darkTheme", "다크 테마", ROW_TOP + rowStep * 2, pickTheme(settings.darkTheme, DARK_THEMES, "darkcloud"), DARK_THEMES)}`
      : dropdown("theme", "일반 테마", ROW_TOP + rowStep, pickTheme(settings.theme, THEMES.map(([id]) => id), "cloudroom"), THEMES.map(([id]) => id));
    // 화면: 채팅 메시지 글자 크기
    const screenHead = ROW_TOP + rowStep * (sync ? 2 : 1) + 62;
    const chatTop = screenHead + ROW_TOP - 25;
    const chatPercent = chatScalePercent();
    const screenRows = `<h2 class="heading" style="top:${screenHead}px">채팅</h2>
    <div class="chat-size-block" style="top:${chatTop}px">
      ${chatSampleMarkup()}
      <div class="volume-label">채팅 메시지 크기</div>
      <input class="volume-slider" data-pref="chatScale" style="--percent:${(chatPercent - CHAT_SCALE_MIN) / (CHAT_SCALE_MAX - CHAT_SCALE_MIN) * 100}%" type="range" min="${CHAT_SCALE_MIN}" max="${CHAT_SCALE_MAX}" value="${chatPercent}" aria-label="채팅 메시지 크기">
      <output class="volume-tooltip" data-volume-for="chatScale">${chatPercent}%</output>
    </div>`;
    return `<h2 class="heading" style="top:25px">테마</h2>
    <div class="toggle-row" style="top:${ROW_TOP}px"><span>시스템 연동</span><input data-pref="systemTheme" type="checkbox" ${sync ? "checked" : ""}></div>
    ${themeRows}
    ${screenRows}`;
  }
  if (settingsTab === "notify") {
    const states = settings.notificationSounds || {};
    const soundsTop = ROW_TOP + ROW_STEP * (IS_MAC ? 1 : 2) + 40;
    return `<h2 class="heading" style="top:25px">알림</h2>
    <h3 class="subheading" style="top:${ROW_TOP - 6}px">메시지 수신 시</h3>
    <div class="toggle-row" style="top:${ROW_TOP + 34}px"><span>트레이 알림</span><input data-pref="chatTrayNotify" type="checkbox" ${settings.chatTrayNotify !== false ? "checked" : ""}></div>
    ${IS_MAC ? "" : `<div class="toggle-row" style="top:${ROW_TOP + 34 + ROW_STEP}px"><span>작업표시줄 아이콘 점멸</span><input data-pref="chatTaskbarFlash" type="checkbox" ${settings.chatTaskbarFlash !== false ? "checked" : ""}></div>`}
    <h2 class="heading" style="top:${soundsTop}px">알림음</h2>${notificationSounds.map((item, index) => `<div class="toggle-row" style="top:${soundsTop + ROW_TOP - 25 + index * ROW_STEP}px"><span class="notice-name" role="button" tabindex="0" data-preview="${escapeHtml(item.id)}">${escapeHtml(item.name)}<i class="notice-tip">미리 듣기</i></span><input data-notify="${escapeHtml(item.id)}" type="checkbox" ${states[item.id] === false ? "" : "checked"}></div>`).join("")}`;
  }
  if (settingsTab === "system") {
    // 맥은 "메뉴 막대에서 보기"가 켜져 있을 때 "앱을 닫으면 메뉴 막대에서만 표시" 줄이 추가되므로, 그 아래 항목을 한 줄 내린다. (shift가 음수면 내려간다)
    const extraRow = IS_MAC && settings.minimizeToTray;
    const shift = (extraRow ? -ROW_STEP : 0) - ROW_STEP; // 맨 위에 "시스템과 함께 자동 실행" 줄이 있으므로 한 줄 내려간다.
    const sleepTop = ROW_TOP + ROW_STEP * (extraRow ? 3 : 2);
    const idle = IDLE_CHOICES.some(([minutes]) => minutes === Number(settings.idleMinutes)) ? Number(settings.idleMinutes) : 30;
    return `<h2 class="heading" style="top:25px">시스템</h2><div class="toggle-row" style="top:${ROW_TOP}px"><span>시스템과 함께 자동 실행</span><input data-pref="startWithSystem" type="checkbox" ${settings.startWithSystem ? "checked" : ""}></div>
    <div class="toggle-row" style="top:${ROW_TOP + ROW_STEP}px"><span>${IS_MAC ? "메뉴 막대에서 보기" : "시스템 트레이에 최소화"}</span><input data-pref="minimizeToTray" type="checkbox" ${settings.minimizeToTray ? "checked" : ""}></div>
    ${extraRow ? `<div class="toggle-row" style="top:${ROW_TOP + ROW_STEP * 2}px"><span>앱을 닫으면 메뉴 막대에서만 표시</span><input data-pref="menuBarOnlyOnClose" type="checkbox" ${settings.menuBarOnlyOnClose ? "checked" : ""}></div>` : ""}
    <div class="toggle-row" style="top:${sleepTop}px"><span>최소화 시 절전 모드 사용</span><input data-pref="sleepOnMinimize" type="checkbox" ${settings.sleepOnMinimize !== false ? "checked" : ""}></div>
    <div class="toggle-row has-hint" style="top:${ROW_TOP + ROW_STEP * 2 - shift}px"><span class="toggle-label"><b>키보드 문자열 구분</b><small>글자 키를 어느 열에서 눌렀는지 구분합니다.</small></span><input data-pref="randomAlphaRows" type="checkbox" ${settings.randomAlphaRows ? "checked" : ""}></div>
    <h2 class="heading" style="top:${254 - shift}px">시간</h2>
    <div class="toggle-row" style="top:${254 - shift + 51}px"><span>24시간제</span><input data-pref="use24h" type="checkbox" ${settings.use24h ? "checked" : ""}></div>
    <div class="volume-label" style="top:${254 - shift + 51 + ROW_STEP + 5}px">자리비움 타이머</div>
    <div class="dropdown" data-dd="idleMinutes" style="top:${254 - shift + 51 + ROW_STEP - 1}px">
      <button type="button" class="dd-button" aria-haspopup="listbox" aria-label="자리비움 타이머 선택"><span>${IDLE_CHOICES.find(([minutes]) => minutes === idle)[1]}</span></button>
      <ul class="dd-list" role="listbox">${IDLE_CHOICES.map(([minutes, name]) => `<li role="option" data-value="${minutes}" class="${minutes === idle ? "selected" : ""}">${name}</li>`).join("")}</ul>
    </div>
    <h2 class="heading" style="top:${420 - shift}px">고급</h2>
    <div class="toggle-row" style="top:${471 - shift}px"><span>로그 기록</span><input data-pref="logEnabled" type="checkbox" ${settings.logEnabled ? "checked" : ""}></div>
    ${settings.logEnabled ? `<div class="toggle-row" style="top:${515 - shift}px"><span>입력 로그 기록</span><input data-pref="inputLogEnabled" type="checkbox" ${settings.inputLogEnabled ? "checked" : ""}></div><button class="open-logs" id="open-logs" style="top:${567 - shift}px">로그 폴더 열기</button>` : ""}
    <button class="reset-settings" id="reset-settings" style="top:${(settings.logEnabled ? 567 + 38 : 471 + 36) + 32 - shift}px">설정 초기화</button>`;
  }
  if (settingsTab === "account") return accountMarkup();
  const labels = [["스피커 음량", "volume", 81, 109, 94], ["키보드 음량", "keyboardVolume", 227, 256, 239.5], ["마우스 음량", "mouseVolume", 296, 325, 309], ["타블렛 음량", "tabletVolume", 365, 394, 379]];
  const tabletShift = SHOW_TABLET ? 0 : 69;
  return `<h2 class="heading" style="top:25px">스피커</h2>
    ${labels.map(([name,key,labelY,sliderY,fieldY],i)=>SHOW_TABLET || i < 3 ? volumeMarkup(name,key,labelY,sliderY,fieldY,i) : "").join("")}
    <h2 class="heading" style="top:167px">장치</h2>
    <div class="toggle-row" style="top:${424 - tabletShift}px"><span>내 입력 소리 듣기</span><input data-pref="listenSelf" type="checkbox" ${settings.listenSelf ? "checked" : ""}></div>
    <div class="toggle-row" style="top:${476 - tabletShift}px"><span>다른 사용자의 소리도 내가 선택한 소리로 듣기</span><input data-pref="othersUseMySounds" type="checkbox" ${settings.othersUseMySounds ? "checked" : ""}></div>
    <div class="toggle-row" style="top:${528 - tabletShift}px"><span>음소거 시 알림 소리도 끄기</span><input data-pref="muteNotificationsOnMute" type="checkbox" ${settings.muteNotificationsOnMute ? "checked" : ""}></div>
    <div class="toggle-row" style="top:${580 - tabletShift}px"><span>자리비움 상태일 때 음소거 전환</span><input data-pref="muteOnIdle" type="checkbox" ${settings.muteOnIdle ? "checked" : ""}></div>
    ${SHOW_EFFECTS ? effectsMarkup(tabletShift - 104) : ""}`;
}

function balanceLabel() {
  return settings.channelBalanceEnabled ? `${settings.channelBalance}:${100 - settings.channelBalance}` : "사용 안 함";
}

function effectsMarkup(shift = 0) {
  const on = !!settings.channelBalanceEnabled;
  return `<h2 class="heading" style="top:${535 - shift}px">효과</h2>
    <div class="toggle-row" style="top:${581 - shift}px"><span>가상 서라운드</span><input data-pref="spatialAudio" type="checkbox" ${settings.spatialAudio ? "checked" : ""}></div>
    <div class="toggle-row" style="top:${633 - shift}px"><span>채널 밸런스</span><input data-pref="channelBalanceEnabled" type="checkbox" ${on ? "checked" : ""}></div>
    <div class="balance-title${on ? "" : " disabled"}" style="top:${687 - shift}px"><span>밸런스 비율</span><b>${balanceLabel()}</b></div>
    <div class="balance-control${on ? "" : " disabled"}" style="top:${725 - shift}px"><span class="person marked"><i></i><b><em>나</em></b></span><div class="balance-slider" style="--ratio:${(settings.channelBalance-BALANCE_MIN)/(BALANCE_MAX-BALANCE_MIN)}"><span class="balance-rail"><i></i></span><input data-pref="channelBalance" type="range" min="${BALANCE_MIN}" max="${BALANCE_MAX}" value="${settings.channelBalance}" ${on ? "" : "disabled"}></div><span class="person thumb-person"><i></i><b></b></span></div>`;
}

function accountMarkup() {
  const nickname = settings.nickname?.trim();
  const handle = settings.handle;
  const hasAccount = !settings.isGuest && !!settings.token;
  const names = nickname && handle
    ? `<b class="profile-nick">${escapeHtml(nickname)}</b><span class="profile-handle">@${escapeHtml(handle)}</span>`
    : `<b class="profile-nick big">${escapeHtml(displayName())}</b>`;
  return `<h2 class="heading" style="top:25px">계정</h2>
    <div class="profile"><button class="profile-emoji" id="pick-emoji" aria-label="아이콘 변경">${emojiImg(settings.emoji)}<span class="tip">아이콘 변경</span></button><div class="profile-names">${names}</div></div>
    <div class="account-buttons"><button id="change-nickname">별명 변경</button>${hasAccount ? '<button id="change-handle">사용자명 변경</button>' : ""}</div>
    <button class="logout-button" id="logout">로그아웃</button>`;
}

function emojiPickerMarkup(fixed = false) {
  return `<div class="emoji-backdrop${fixed ? " fixed" : ""}" id="emoji-backdrop"><section class="emoji-picker" role="dialog" aria-label="아이콘 변경"><div class="emoji-scroll" id="emoji-scroll"><div class="emoji-grid">${emojiIds.map(id => `<button type="button" data-emoji="${id}" class="${id === settings.emoji ? "selected" : ""}">${emojiImg(id)}</button>`).join("")}</div></div><div class="emoji-scrollbar" id="emoji-scrollbar" aria-hidden="true"><div class="emoji-thumb"></div></div></section></div>`;
}

function bindFadingScrollbar(content, scrollbar) {
  if (!content || !scrollbar) return null;
  const thumb = scrollbar.querySelector(".emoji-thumb, .chat-thumb");
  let hideTimer;
  let dragStart = null;
  const update = () => {
    const maxScroll = Math.max(0, content.scrollHeight - content.clientHeight);
    scrollbar.classList.toggle("no-overflow", maxScroll === 0);
    const thumbHeight = Math.max(28, scrollbar.clientHeight * content.clientHeight / Math.max(content.scrollHeight, 1));
    const travel = scrollbar.clientHeight - thumbHeight;
    thumb.style.height = `${thumbHeight}px`;
    thumb.style.transform = `translateY(${maxScroll === 0 ? 0 : travel * content.scrollTop / maxScroll}px)`;
  };
  const reveal = () => {
    scrollbar.classList.add("shown");
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => { if (!scrollbar.matches(":hover")) scrollbar.classList.remove("shown"); }, 2000);
  };
  const hideAfterPause = () => { clearTimeout(hideTimer); hideTimer = setTimeout(() => scrollbar.classList.remove("shown"), 2000); };
  content.addEventListener("scroll", () => { update(); reveal(); }, { passive: true });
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
    reveal();
  });
  thumb.addEventListener("pointermove", event => {
    if (!dragStart) return;
    const travel = scrollbar.clientHeight - thumb.offsetHeight;
    const scrollable = content.scrollHeight - content.clientHeight;
    content.scrollTop = dragStart.scrollTop + (event.clientY - dragStart.y) * scrollable / Math.max(travel, 1);
  });
  thumb.addEventListener("pointerup", () => { dragStart = null; hideAfterPause(); });
  update();
  return update;
}

// 아이콘 선택 창은 설정 - 계정과 구름의 내 프로필에서 같이 쓴다.
function bindEmojiPicker() {
  bindEmojiScroll();
  document.querySelector("#emoji-backdrop")?.addEventListener("click", event => {
    const choice = event.target.closest?.("[data-emoji]");
    if (choice) {
      settings.emoji = choice.dataset.emoji; void persist(); sendSounds();
      if (profileData && profileData.slot === mySlot) profileData.emoji = settings.emoji;
      refreshMembers();
    }
    emojiPickerOpen = false; profileEmojiPicker = false; render();
  });
}

function bindEmojiScroll() {
  bindFadingScrollbar(document.querySelector("#emoji-scroll"), document.querySelector("#emoji-scrollbar"));
}

function effectiveEmoji() { return sleeping ? SLEEP_EMOJI : (settings.emoji || DEFAULT_EMOJI); }

function refreshMembers() {
  const mine = sessionMembers.find(member => member.slot === mySlot);
  if (mine) mine.emoji = effectiveEmoji();
  const membersEl = document.querySelector(".members");
  if (membersEl) { setMembersHtml(membersEl); updateEdgeFades(document.querySelector("#members-area")); }
}

// 자리비움 판단(마지막 입력 시각과 시간 경과)은 입력을 감지하는 Rust가 하고, 상태가 바뀔 때만 여기로 알려 준다.
// 서버에 알리는 일도 Rust가 하고, 화면은 자리비움 이모지만 바꾼다. (창이 보이지 않는 동안 바뀐 것은 창이 보일 때 알려 준다)
function setSleeping(next) {
  if (sleeping === next) return;
  sleeping = next;
  refreshMembers();
}

function sendNick() {
  if (!sessionJoined) return;
  void invoke("send_session_text", { text: JSON.stringify({ t: "nick", nick: displayName() }) }).catch(() => {});
}

function returnView() { return sessionJoined ? "session" : "home"; }

function sendSounds() {
  if (!sessionJoined) return;
  const text = JSON.stringify({ t: "sounds", key: settings.keyboardSound, mouse: settings.mouseSound, pen: settings.tabletSound, emoji: effectiveEmoji() });
  void invoke("send_session_text", { text }).catch(() => {});
}

function volumeMarkup(label, key, yLabel, ySlider, yField, index) {
  const deviceKey = index === 0 ? "speakerDevice" : ["", "keyboardSound", "mouseSound", "tabletSound"][index];
  const soundCategory = [null, "Key", "Mouse", "Pen"][index];
  const choices = index === 0
    ? [["", "기본 출력 장치"], ...audioDevices.map(device => [device.deviceId, device.label])]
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
  tooltip.style.top = `${slider.offsetTop - tooltip.offsetHeight - 11}px`;
}

function bindHome() {
  document.querySelector("#create-room").addEventListener("click", () => { if (sessionAttempting) return; noticeAnchor = null; sessionIntent = "create"; void unlockAudio(); void connectSession(); });
  document.querySelector("#join-room").addEventListener("click", () => {
    if (sessionAttempting) return;
    noticeAnchor = "join";
    const code = document.querySelector("#room-code").value.trim().toUpperCase();
    if (code.length !== 6) { notify("구름 코드를 6자리로 입력해 주세요."); return; }
    sessionIntent = "join"; roomCode = code; void unlockAudio(); void connectSession();
  });
  document.querySelector("#find-room").addEventListener("click", () => {
    if (sessionAttempting) return;
    // 오프라인 자리가 남아 있는 구름이 있으면 무작위 참가 전에 돌아갈지 묻는다.
    if (latestReturnSeat(settings)) { returnDialogOpen = true; render(); return; }
    enterRoom("random");
  });
  document.querySelector("#room-code").addEventListener("keydown", e => { if (e.key === "Enter") document.querySelector("#join-room").click(); });
}

function enterRoom(intent, code = "") {
  if (sessionAttempting) return;
  noticeAnchor = intent === "random" ? "find" : "join";
  sessionIntent = intent; roomCode = code;
  void unlockAudio(); void connectSession();
}

// 자리 기록은 시간이 지나면 사라지므로 홈 화면의 버튼 색을 주기적으로 맞춘다.
// 화면이 보일 때만 돌린다. (최소화나 트레이로 숨겨진 동안에는 WebView를 깨우지 않는다)
let returningTimer = 0;
function syncReturningTimer() {
  clearInterval(returningTimer);
  returningTimer = 0;
  if (document.hidden) return;
  returningTimer = setInterval(() => {
    if (view === "home") document.querySelector("#find-room")?.classList.toggle("returning", !!latestReturnSeat(settings));
  }, 5000);
}
document.addEventListener("visibilitychange", syncReturningTimer);
syncReturningTimer();

// 홈 화면의 버튼(공개된 구름 찾기, 코드 입력의 화살표) 위에 알림을 띄운다. 호버 말풍선 자리에 대신 표시된다.
function clearButtonNotice() {
  clearTimeout(noticeTimer);
  document.querySelectorAll(".btn-notice").forEach(notice => notice.remove());
  document.querySelectorAll(".notifying").forEach(button => button.classList.remove("notifying"));
}

function showButtonNotice(anchor, message, duration) {
  document.querySelector("#toast")?.classList.remove("visible");
  clearButtonNotice();
  const button = document.querySelector(anchor === "find" ? "#find-room" : "#join-room");
  if (!button) return;
  const notice = document.createElement("span");
  notice.className = "btn-notice";
  notice.setAttribute("role", "status");
  notice.textContent = message;
  button.append(notice);
  button.classList.add("notifying");
  void notice.offsetWidth;
  notice.classList.add("visible");
  if (duration > 0) {
    noticeTimer = setTimeout(() => {
      notice.classList.remove("visible");
      setTimeout(() => { notice.remove(); button.classList.remove("notifying"); }, 200);
    }, duration);
  }
}

// 구름 연결/참가 관련 알림. 공개된 구름 찾기·코드 입력 버튼을 눌렀다면 그 버튼 위에, 아니면 창 맨 위에 띄운다.
function notify(message, duration = 5000) {
  if (view === "home" && noticeAnchor) showButtonNotice(noticeAnchor, message, duration);
  else { clearButtonNotice(); showToast(message, null, null, duration); }
}

// 코드 바로 위에 뜨는 작은 말풍선
function showCopyTip(message) {
  const wrap = document.querySelector(".code-wrap");
  if (!wrap) return;
  let tip = wrap.querySelector(".copy-tip");
  if (!tip) {
    tip = document.createElement("span");
    tip.className = "copy-tip";
    tip.setAttribute("role", "status");
    wrap.append(tip);
  }
  tip.textContent = message;
  void tip.offsetWidth;
  tip.classList.add("visible");
  wrap.classList.add("copied");
  clearTimeout(copyTipTimer);
  copyTipTimer = setTimeout(() => { tip.classList.remove("visible"); wrap.classList.remove("copied"); }, 1000);
  // 복사한 직후에는 커서가 코드 위에 있어도 "클릭해 복사" 안내를 5초 동안 보여 주지 않는다.
  wrap.classList.add("hint-muted");
  clearTimeout(copyHintTimer);
  copyHintTimer = setTimeout(() => wrap.classList.remove("hint-muted"), 5000);
}

function setOptionsOpen(open) {
  optionsOpen = open;
  if (open && mutePopupOpen) setMutePopupOpen(false);
  document.querySelector("#session-options")?.classList.toggle("open", open);
  document.querySelector("#more-options")?.setAttribute("aria-expanded", String(open));
}

function calmText() {
  return `진정하세요 ${Array(calmExclamations).fill("!").join(" ")}`;
}

function setCalm(on) {
  calmOn = on;
  if (!on) calmExclamations = 3;
  const text = document.querySelector("#calm-text");
  if (on && text) text.textContent = calmText();
  document.querySelector("#calm-bubble")?.classList.toggle("on", on);
}

function resetChatCooldown() {
  clearTimeout(chatBlockResetTimer);
  clearTimeout(chatCooldownTimer);
  chatBlockedUntil = 0;
  chatLocalBlocks = 0;
  chatSentTimes = [];
  setCalm(false);
  document.querySelector("#chat-send-anchor")?.classList.remove("shake");
  document.querySelector("#chat-panel")?.classList.remove("chat-cooldown");
}

function noteChatBlocked(ms, countAttempt = true) {
  if (Date.now() >= chatBlockedUntil) calmExclamations = 3;
  else if (countAttempt) calmExclamations = Math.min(20, calmExclamations + 1);
  chatBlockedUntil = Date.now() + ms - 150;
  document.querySelector("#chat-panel")?.classList.add("chat-cooldown");
  clearTimeout(chatCooldownTimer);
  chatCooldownTimer = setTimeout(() => {
    document.querySelector("#chat-panel")?.classList.remove("chat-cooldown");
  }, Math.max(0, chatBlockedUntil - Date.now()));
  clearTimeout(chatBlockResetTimer);
  setCalm(true);
  chatBlockResetTimer = setTimeout(() => { setCalm(false); chatLocalBlocks = 0; }, ms + 1000);
}

function shakeChatSend() {
  const anchor = document.querySelector("#chat-send-anchor");
  if (!anchor) return;
  anchor.classList.remove("shake");
  void anchor.offsetWidth;
  anchor.classList.add("shake");
}

function restoreBlockedChat() {
  const input = document.querySelector("#chat-input");
  if (!input || input.value || !lastChatText) return;
  input.value = lastChatText;
  chatDraft = lastChatText;
  autosizeChatInput(input);
}

function bindSession() {
  // 설정 창이 열려 있으면 떠나기/더보기 버튼이 그려지지 않으므로 없는 경우를 허용한다.
  document.querySelector("#leave-room")?.addEventListener("click", () => { setOptionsOpen(false); leaveDialogOpen = true; render(); });
  document.querySelector("#more-options")?.addEventListener("click", () => setOptionsOpen(!optionsOpen));
  // 좌클릭은 음소거 전환, 우클릭은 스피커 음량 슬라이더를 연다.
  const muteButton = document.querySelector("#mute-others");
  muteButton?.addEventListener("click", toggleMuteOthers);
  muteButton?.addEventListener("contextmenu", event => { event.preventDefault(); setMutePopupOpen(!mutePopupOpen); });
  const muteSlider = document.querySelector("#mute-volume");
  muteSlider?.addEventListener("input", () => {
    settings.volume = Number(muteSlider.value);
    muteSlider.style.setProperty("--percent", `${muteSlider.value}%`);
    const value = document.querySelector("#mute-volume-value");
    if (value) value.textContent = `${muteSlider.value}%`;
    syncSoundState();
    syncSpeakerIcon();
  });
  muteSlider?.addEventListener("change", () => { void persist(); });
  bindEdgeFades(document.querySelector("#members-area"));
  bindEdgeFades(document.querySelector("#chat-area"));
  const chatBody = chatScrollBody();
  const chatInput = document.querySelector("#chat-input");
  if (chatInput) {
    chatInputScroll = bindFadingScrollbar(chatInput, document.querySelector("#chat-scrollbar"));
    chatInput.value = chatDraft;
    autosizeChatInput(chatInput);
  }
  if (chatBody) {
    fitChatNicks(chatBody);
    setChatScroll(chatBody, chatScrollState.stick ? chatBody.scrollHeight : chatScrollState.top);
    chatBody.addEventListener("scroll", () => {
      chatScrollState = { stick: nearChatBottom(chatBody), top: chatBody.scrollTop };
      if (performance.now() >= chatSuppressUntil) chatSeen();
      if (chatBody.scrollTop < 60) showOlderChat(chatBody);
    }, { passive: true });
    chatBody.addEventListener("wheel", () => chatSeen(), { passive: true });
    bindChatLinks(chatBody);
  }
  if (chatInput) {
    chatInput.addEventListener("input", () => { chatDraft = chatInput.value; autosizeChatInput(chatInput); });
    const sendChat = () => {
      const text = chatInput.value.trim();
      if (!text) return;
      const nowMs = Date.now();
      if (chatBlockedUntil && nowMs >= chatBlockedUntil) { chatBlockedUntil = 0; chatSentTimes = []; }
      chatSentTimes = chatSentTimes.filter(time => nowMs - time <= CHAT_WINDOW_MS);
      if (nowMs < chatBlockedUntil || chatSentTimes.length >= CHAT_BURST_COUNT) {
        chatLocalBlocks++;
        noteChatBlocked(CHAT_COOLDOWN_MS);
        shakeChatSend();
        void invoke("send_session_text", { text: JSON.stringify({ t: "chat", text }) }).catch(() => {});
        return;
      }
      lastChatText = text;
      chatSentTimes.push(nowMs);
      chatInput.value = ""; chatDraft = "";
      autosizeChatInput(chatInput);
      void invoke("send_session_text", { text: JSON.stringify({ t: "chat", text }) }).catch(() => { chatInput.value = text; chatDraft = text; autosizeChatInput(chatInput); showToast("메시지를 보내지 못했어요."); });
    };
    chatInput.addEventListener("keydown", event => {
      if (event.key !== "Enter" || event.shiftKey || event.isComposing || event.keyCode === 229) return;
      event.preventDefault();
      sendChat();
    });
    document.querySelector("#chat-send")?.addEventListener("pointerdown", event => event.preventDefault());
    document.querySelector("#chat-send")?.addEventListener("click", () => { sendChat(); chatInput.focus(); });
  }
  document.querySelector("#chat-toggle")?.addEventListener("click", event => {
    // 처음 켤 때만 확인 팝업을 거친다. 켠 뒤 5분이 지나면 이 토글은 잠긴다.
    event.preventDefault();
    if (roomHost !== mySlot) return;
    if (chatLocked()) { blockSwitch("chat", CHAT_TIP_LOCKED); return; }
    if (settings.pinChat && roomChat) { blockSwitch("chat", PIN_TIP_BLOCKED); return; }
    if (roomChat) { sendChatEnabled(false); return; }
    if (!noticeSeen("chat")) { openNoticeDialog(() => { chatDialogOpen = true; }); return; }
    sendChatEnabled(true);
  });
  document.querySelectorAll("#session-options .switch[data-pin]").forEach(sw => sw.addEventListener("contextmenu", event => {
    event.preventDefault();
    togglePin(sw.dataset.pin);
  }));
  // macOS 트랙패드 우클릭은 click 없이 체크박스에 change만 일으켜 스위치가 저절로 넘어간다. 실제 상태로 되돌린다.
  // (일반 클릭은 preventDefault로 취소되므로 change가 오지 않는다)
  for (const [id, current] of [["#public-toggle", () => roomPublic], ["#chat-toggle", () => roomChat]]) {
    const input = document.querySelector(id);
    input?.addEventListener("change", () => { input.checked = !!current(); });
  }
  document.querySelectorAll("#session-options .switch[data-pin]").forEach(sw => sw.addEventListener("pointerleave", () => {
    const tip = sw.querySelector(".pin-tip");
    if (!tip?.dataset.blocked) return;
    delete tip.dataset.blocked; tip.classList.remove("shake");
    setTimeout(refreshSwitchTips, 160); // 안내가 사라진 뒤에 글을 바꾼다.
  }));
  const membersEl = document.querySelector(".members");
  membersEl?.addEventListener("click", event => {
    const member = event.target.closest(".member");
    if (member) requestProfile(Number(member.dataset.slot));
  });
  membersEl?.addEventListener("contextmenu", event => {
    const member = event.target.closest(".member");
    if (!member) return;
    event.preventDefault();
    openMemberMenu(Number(member.dataset.slot), event.clientX, event.clientY);
  });
  document.querySelector("#copy-code")?.addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(roomCode); showCopyTip("복사 완료 !"); }
    catch { showCopyTip("복사 실패"); }
  });
  document.querySelector("#public-toggle")?.addEventListener("click", event => {
    event.preventDefault();
    if (roomHost !== mySlot) return;
    if (settings.pinPublic && roomPublic) { blockSwitch("public", PIN_TIP_BLOCKED); return; }
    if (!roomPublic && !noticeSeen("public")) { openNoticeDialog(() => { publicDialogOpen = true; }); return; }
    setRoomPublic(!roomPublic);
  });
}

// 프로필은 서버에서 받아온다. 본인 프로필도 같은 방식으로 요청한다.
function requestProfile(slot) {
  if (!Number.isInteger(slot)) return;
  clearTimeout(profileTimer);
  const fail = () => showToast("프로필을 불러오지 못했어요.");
  profileTimer = setTimeout(fail, 4000);
  invoke("send_session_text", { text: JSON.stringify({ t: "profile", slot }) }).catch(() => { clearTimeout(profileTimer); fail(); });
}

function closeMemberMenu() { document.querySelector("#member-menu")?.remove(); }

// 메뉴의 음소거 단추. 사용자 음량이 0%이면 "음소거 해제"로 보이고 강조색으로 칠한다.
function updateMemberMenuMute(menu, member) {
  const button = menu.querySelector('[data-action="mute"]');
  if (!button) return;
  const muted = isMuted(member);
  button.textContent = muted ? "음소거 해제" : "음소거";
  button.classList.toggle("active", muted);
}

function openMemberMenu(slot, x, y) {
  closeMemberMenu();
  const member = sessionMembers.find(candidate => candidate.slot === slot);
  if (!member) return;
  setOptionsOpen(false);
  const menu = document.createElement("div");
  menu.id = "member-menu";
  menu.className = "member-menu";
  menu.setAttribute("role", "menu");
  const muteItem = `<button type="button" role="menuitem" data-action="mute"${slot === mySlot ? " disabled" : ""}>음소거</button>`;
  menu.innerHTML = `<button type="button" role="menuitem" data-action="profile">프로필</button>${slot === mySlot ? "" : '<div class="menu-volume"><span>사용자 음량</span><input type="range" min="0" max="100" aria-label="사용자 음량"><output class="volume-tooltip"></output></div>'}${muteItem}`;
  const paintVolume = value => {
    const slider = menu.querySelector(".menu-volume input");
    if (!slider) return;
    slider.value = String(value);
    slider.style.setProperty("--percent", `${value}%`);
  };
  menu.addEventListener("click", event => {
    const action = event.target.closest("[data-action]")?.dataset.action;
    if (!action) return;
    if (action === "profile") { closeMemberMenu(); requestProfile(slot); return; }
    if (action !== "mute") return;
    // 음소거(0%)나 음소거 해제(100%)는 메뉴를 닫지 않고 음량과 단추만 바꾼다.
    const volume = isMuted(member) ? 100 : 0;
    setUserVolume(member, volume);
    paintVolume(volume);
    void persist();
    updateMemberMenuMute(menu, member);
  });
  document.querySelector("#app").append(menu);
  updateMemberMenuMute(menu, member);
  const volumeRow = menu.querySelector(".menu-volume");
  if (volumeRow) {
    const slider = volumeRow.querySelector("input");
    const tooltip = volumeRow.querySelector(".volume-tooltip");
    const showTooltip = () => { tooltip.textContent = `${slider.value}%`; positionVolumeTooltip(slider, tooltip); };
    volumeRow.style.display = "none";
    menu.style.width = `${Math.ceil(menu.getBoundingClientRect().width * 1.2)}px`;
    volumeRow.style.display = "";
    const paint = value => slider.style.setProperty("--percent", `${value}%`);
    slider.value = String(userVolume(member));
    paint(slider.value);
    slider.addEventListener("input", () => { paint(slider.value); setUserVolume(member, Number(slider.value)); showTooltip(); updateMemberMenuMute(menu, member); });
    slider.addEventListener("change", () => { void persist(); });
    slider.addEventListener("mouseenter", showTooltip);
    slider.addEventListener("focus", showTooltip);
  }
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(x, window.innerWidth - rect.width - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, window.innerHeight - rect.height - 8))}px`;
}

document.addEventListener("pointerdown", event => {
  // 안내 팝업의 버튼을 눌러도 더보기 메뉴는 그대로 둔다.
  if (optionsOpen && !event.target.closest?.("#session-options, #more-options, .modal-backdrop")) setOptionsOpen(false);
  if (mutePopupOpen && !event.target.closest?.("#mute-popup, #mute-others")) setMutePopupOpen(false);
  if (!event.target.closest?.("#member-menu")) closeMemberMenu();
});
document.addEventListener("keydown", event => {
  if (event.key !== "Escape" || inputAccessDialog) return;
  closeMemberMenu();
  if (mutePopupOpen) { setMutePopupOpen(false); return; }
  if (changelogDialog) { changelogDialog = null; render(); return; }
  if (profileEmojiPicker) { profileEmojiPicker = false; render(); return; }
  if (!settingsOpen) return;
  if (document.querySelector(".dropdown.open")) { closeDropdowns(); return; }
  if (emojiPickerOpen) { emojiPickerOpen = false; render(); return; }
  if (resetDialogOpen) { resetDialogOpen = false; render(); return; }
  if (guestConfirmOpen || document.querySelector(".modal-backdrop")) return;
  settingsOpen = false;
  render();
});
window.addEventListener("blur", closeMemberMenu);
window.addEventListener("resize", closeMemberMenu);

async function connectSession() {
  if (sessionAttempting) return;
  // 입력 모니터링 권한 확인은 가볍기 때문에 구름에 들어갈 때마다 한다. 연결이 끊겼다가 다시 붙는 경우는 제외한다.
  if (IS_MAC && !reconnecting) void promptInputAccess();
  const attemptId = ++sessionAttemptId;
  pendingSessionEvents = [];
  sessionConnected = false; sessionJoined = false; sessionAttempting = true;
  sessionFallback = null;
  const seat = sessionIntent === "join" ? findReturnSeat(settings, roomCode) : null;
  if (seat) {
    sessionFallback = sessionIntent;
    sessionIntent = "rejoin";
    settings.resumeCode = seat.code; settings.resumeKey = seat.key; settings.leftAt = seat.leftAt;
  }
  diagnosticLog(`session: connecting (intent=${sessionIntent}, code=${isResumeIntent() ? settings.resumeCode : sessionIntent === "join" ? roomCode : "-"})`);
  try {
    await sessionDisconnect;
    if (attemptId !== sessionAttemptId) return;
    const initialMessages = await invoke("connect_session", {
      connectionId: attemptId,
      serverUrl: settings.serverUrl, nickname: displayName(), emoji: effectiveEmoji(), token: settings.token,
      keySound: settings.keyboardSound, mouseSound: settings.mouseSound, penSound: settings.tabletSound,
      create: sessionIntent === "create", code: isResumeIntent() ? settings.resumeCode : sessionIntent === "join" ? roomCode : null, random: sessionIntent === "random",
      resumeKey: isResumeIntent() ? settings.resumeKey : null,
      gid: settings.gid || null,
      // 서버가 다시 켜져 방이 사라졌으면 서버가 이 입장권을 검증해 방과 자리를 다시 만든다.
      ticket: sessionIntent === "resume" && settings.roomTicket?.code === settings.resumeCode ? settings.roomTicket.token : null,
      public: sessionIntent === "create" && !!settings.pinPublic, chat: sessionIntent === "create" && !!settings.pinChat,
    });
    if (attemptId === sessionAttemptId) {
      sessionAttempting = false; sessionConnected = true;
      for (const message of initialMessages) {
        if (attemptId !== sessionAttemptId) return;
        handleSessionMessage(message);
      }
      for (const event of pendingSessionEvents.splice(0)) {
        if (attemptId !== sessionAttemptId) return;
        dispatchSessionEvent(event.type, event.payload);
      }
      if (attemptId !== sessionAttemptId) return;
      if (!sessionJoined) {
        notify("구름 생성 응답을 기다리는 중...", 0);
        clearTimeout(roomAckTimer);
        roomAckTimer = setTimeout(() => {
          if (attemptId !== sessionAttemptId || sessionJoined) return;
          leaveSession();
          notify("서버가 구름 생성 응답을 보내지 않았습니다.");
        }, 15000);
      }
    }
  } catch (error) {
    if (attemptId !== sessionAttemptId) return;
    sessionAttempting = false;
    console.error("Cloudroom WebSocket 연결 오류", error);
    const reason = String(error?.message || error);
    diagnosticLog(`session: connect failed (intent=${sessionIntent}): ${reason}`);
    if (reconnecting && !reason.includes("websocket_http_401")) { showOffline(); return; }
    if (reconnecting) { reconnectFailed("로그인 인증이 만료되어 구름에 다시 연결할 수 없습니다."); return; }
    if (!reason.includes("websocket_http_") && !(await serverReachable())) { showOffline(); return; }
    notify(reason.includes("websocket_http_401") ? "로그인 인증이 만료되어 구름에 연결할 수 없습니다." : `서버에 연결하지 못했습니다. (${reason})`);
  }
}

// notified: 채팅 알림음과 입장 알림음을 Rust가 이미 재생했다는 표시. 그러면 화면만 갱신한다.
function handleSessionMessage(raw, notified = false, toasted = false) {
  let message; try { message = JSON.parse(raw); } catch { return; }
  if (message.t === "joined") {
    resetChatCooldown();
    clearTimeout(roomAckTimer);
    sessionVolumes.clear();
    diagnosticLog(`session: joined room=${message.code} slot=${message.me} host=${message.host} members=${(message.members || []).length} intent=${sessionIntent}`);
    const draft = reconnecting && roomCode === message.code ? chatDraft : "";
    if (reconnecting) diagnosticLog("session: reconnected after connection loss");
    clearOffline();
    sessionJoined = true; roomCode = message.code || roomCode; mySlot = message.me ?? -1; sessionMembers = message.members || []; seatBySlot.clear(); syncSeats(); roomPublic = !!message.public; roomChat = !!message.chat; setChatLock(message); restoreChat(roomCode, message.history); chatDialogOpen = false; chatDraft = draft; roomHost = message.host ?? -1; optionsOpen = false; mutePopupOpen = false;
    sleeping = false;
    view = "session"; render();
    if (sessionIntent !== "resume") playNotification("cloud_enter");
  } else if (message.t === "resume") {
    forgetSeat(settings, message.code || roomCode);
    settings.resumeCode = message.code || roomCode; settings.resumeKey = message.key || null; settings.leftAt = null; void persist();
  } else if (message.t === "members") {
    logMemberChanges(sessionMembers, message.members || [], message.host ?? -1);
    if (!notified) announceEntries(sessionMembers, message.members || []);
    sessionMembers = message.members || []; roomPublic = !!message.public; roomChat = !!message.chat; setChatLock(message); if (roomChat) chatDialogOpen = false; roomHost = message.host ?? -1;
    syncSeats();
    if (view === "session" && (leaveDialogOpen || !updateSessionView())) render();
  }
  else if (message.t === "gid") {
    // 서버가 발급한 게스트 식별 값. 이 기기에만 저장하고, 다음 입장부터 보여 주면 서버가 같은 게스트로 알아본다.
    if (typeof message.gid === "string" && message.gid && message.gid !== settings.gid) { settings.gid = message.gid; void persist(); }
  } else if (message.t === "ticket") {
    if (sessionJoined && message.code === roomCode && typeof message.ticket === "string") { settings.roomTicket = { code: message.code, token: message.ticket }; schedulePersist(); }
  }
  else if (message.t === "chat") receiveChat(message, notified, toasted);
  else if (message.t === "chat_blocked") {
    noteChatBlocked(Number(message.ms) || CHAT_COOLDOWN_MS, chatLocalBlocks === 0);
    if (chatLocalBlocks > 0) chatLocalBlocks--;
    else { shakeChatSend(); restoreBlockedChat(); }
  }
  else if (message.t === "profile") {
    clearTimeout(profileTimer);
    if (profileData && profileData.slot === message.slot && document.querySelector("#profile-dialog")) { profileData = message; updateProfileStats(); return; }
    profileData = message;
    if (view === "session") { render(); startProfileRefresh(); }
  }
  else if (message.t === "left") { diagnosticLog("session: left (confirmed by server)"); leaveSession(true); }
  else if (message.t === "error") {
    clearTimeout(roomAckTimer);
    diagnosticLog(`session: server error ${message.error} (intent=${sessionIntent})`);
    if (sessionIntent === "rejoin" && message.error === "not_found") {
      // 대기 시간이 지나 자리가 정리된 경우: 일반 입장으로 다시 시도한다.
      forgetSeat(settings, settings.resumeCode);
      const fallback = sessionFallback || "join";
      clearResume(); leaveSession(); sessionIntent = fallback; void connectSession(); return;
    }
    const resuming = sessionIntent === "resume";
    if (resuming && message.error === "not_found") { forgetSeat(settings, settings.resumeCode); clearResume(); }
    if (reconnecting) { reconnectFailed("구름이 닫혀 다시 연결하지 못했어요."); return; }
    const messageText = ({ not_found: "구름을 찾지 못했습니다.", room_full: "구름이 가득 찼습니다.", already_in_room: "이미 구름에 참가 중입니다.", server_full: "서버가 가득 찼습니다.", no_public_rooms: "공개된 구름을 찾을 수 없어요." })[message.error] || "참가하지 못했습니다.";
    leaveSession();
    if (!resuming) notify(messageText);
  }
}

function clearResume() {
  if (!settings.resumeCode && !settings.resumeKey && !settings.leftAt && !settings.roomTicket) return;
  settings.resumeCode = null; settings.resumeKey = null; settings.leftAt = null; settings.roomTicket = null;
  void persist();
}

// 입장권은 1분마다, 멤버가 바뀔 때마다 오므로 저장을 조금 모아서 한다.
let persistTimer;
function schedulePersist() {
  clearTimeout(persistTimer);
  persistTimer = setTimeout(() => void persist(), 1000);
}

function setChatLock(message) {
  chatLockAt = roomChat ? Date.now() + Math.max(0, Number(message.chatLock) || 0) : 0;
  scheduleChatLock();
}

// 구름에 다시 연결하지 못하면 연결 끊김 팝업을 닫고 홈으로 돌아간다.
function reconnectFailed(message) {
  diagnosticLog(`session: reconnect failed: ${message}`);
  clearOffline();
  leaveSession();
  showToast(message);
}

// "떠나기"로 나간 뒤에도 서버가 자리를 오프라인으로 유지하는 시간(서버 LEAVE_GRACE와 같게 맞춘다).
const isResumeIntent = () => sessionIntent === "resume" || sessionIntent === "rejoin";
// 방금 나간 구름의 자리가 아직 남아 있는지. 시간이 지났으면 기록을 지운다.
function leftSeatValid() {
  if (!settings.leftAt) return false;
  if (!settings.resumeCode || !settings.resumeKey || Date.now() - settings.leftAt >= LEFT_GRACE_MS) { clearResume(); return false; }
  return true;
}

async function resumeSession() {
  sessionIntent = "resume";
  await connectSession();
  return sessionJoined;
}

async function enterHome() {
  if (settings.resumeCode && settings.resumeKey && !leftSeatValid() && await resumeSession()) return;
  if (settings.isGuest && !settings.token) { view = "home"; render(); return; }
  await openHome();
}

function syncSeats() {
  syncSoundState();
  if (!sessionJoined) { seatBySlot.clear(); return; }
  const present = new Set(sessionMembers.map(member => member.slot));
  for (const slot of [...seatBySlot.keys()]) if (!present.has(slot) || slot === mySlot) seatBySlot.delete(slot);
  const used = new Set(seatBySlot.values());
  const all = Array.from({ length: 16 }, (_, index) => index);
  for (const member of sessionMembers) {
    if (member.slot === mySlot || seatBySlot.has(member.slot)) continue;
    const free = all.filter(seat => !used.has(seat));
    const pool = free.length ? free : all;
    const seat = pool[Math.floor(Math.random() * pool.length)];
    seatBySlot.set(member.slot, seat);
    used.add(seat);
  }
}

function placementFor(slot) {
  if (slot === "local") return { left: 1, right: 1, azimuth: 0, depth: 0.3, spread: 0.3, eq: !!settings.spatialAudio };
  if (!seatBySlot.has(slot)) syncSeats();
  const seat = seatBySlot.get(slot);
  if (seat === undefined) return null;
  const x = SEAT_X[seat % 4];
  const depth = Math.floor(seat / 4) / 3;
  let left = 1;
  let right = 1;
  if (settings.channelBalanceEnabled) {
    const balance = Math.max(BALANCE_MIN, Math.min(BALANCE_MAX, Number(settings.channelBalance) || 60));
    const far = (100 - balance) / balance;
    const strength = Math.abs(x) > 0.5 ? 1 : 0.5;
    const farGain = 1 - strength * (1 - far);
    if (x < 0) right = farGain; else left = farGain;
  }
  return { left, right, azimuth: settings.channelBalanceEnabled ? x : 0, depth, spread: Math.abs(x), eq: !!settings.spatialAudio };
}

function playNotification(id, force) {
  if (!force && settings.muteOnIdle && sleeping) return;
  if (!force && settings.muteOthers && settings.muteNotificationsOnMute) return; // 음소거 중에는 알림 소리도 끈다.
  const url = notificationUrl(id);
  if (!url) return;
  if (!force && settings.notificationSounds?.[id] === false) return;
  const gain = Math.max(0, Math.min(1, settings.volume / 100));
  if (gain <= 0) return;
  if (nativeAudio) {
    invoke("play_sound", { url, gain }).catch(() => playWebAudio(url, gain, id, null));
    return;
  }
  playWebAudio(url, gain, id, null);
}

// 안내음은 음소거나 알림음 설정과 상관없이 스피커 음량으로 재생한다. 스피커 음량이 0이면 재생하지 않는다.
function playSystemSound(id) {
  const url = systemSoundUrl(id);
  const gain = Math.max(0, Math.min(1, settings.volume / 100));
  if (!url || gain <= 0) return;
  if (nativeAudio) {
    invoke("play_sound", { url, gain }).catch(() => playWebAudio(url, gain, id, null));
    return;
  }
  playWebAudio(url, gain, id, null);
}

function playCloudEnter() { playNotification("cloud_enter"); }

function announceEntries(previous, next) {
  if (!previous.length) return;
  const known = new Set(previous.map(member => member.cid || `slot-${member.slot}`));
  const entered = next.filter(member => member.slot !== mySlot && !member.reconnected && !known.has(member.cid || `slot-${member.slot}`) && !isMuted(member));
  if (entered.length) playCloudEnter();
}

function logMemberChanges(previous, next, host) {
  const before = new Map(previous.map(member => [member.cid || `slot-${member.slot}`, member]));
  const after = new Map(next.map(member => [member.cid || `slot-${member.slot}`, member]));
  for (const [key, member] of after) {
    const old = before.get(key);
    if (!old) diagnosticLog(`session: member joined: ${member.nick} (slot ${member.slot})`);
    else if (!old.offline && member.offline) diagnosticLog(`session: member went offline (connection lost): ${member.nick} (slot ${member.slot})`);
    else if (old.offline && !member.offline) diagnosticLog(`session: member came back online: ${member.nick} (slot ${member.slot})`);
  }
  for (const [key, member] of before) {
    if (after.has(key)) continue;
    diagnosticLog(member.offline ? `session: member removed after staying offline (grace expired): ${member.nick} (slot ${member.slot})` : `session: member left: ${member.nick} (slot ${member.slot})`);
  }
  const oldHost = previous.find(member => member.slot === roomHost)?.nick;
  const newHost = next.find(member => member.slot === host)?.nick;
  if (previous.length && oldHost !== newHost) diagnosticLog(`session: host changed: ${oldHost ?? "-"} -> ${newHost ?? "-"}`);
}

function handleSessionClosed(reason) {
  diagnosticLog(`session: socket closed (reason=${String(reason || "-")}, joined=${sessionJoined}, resumable=${!!settings.resumeKey})`);
  if (!sessionConnected && !sessionJoined && !sessionAttempting) return;
  clearTimeout(roomAckTimer);
  const wasJoined = sessionJoined;
  if (wasJoined && settings.resumeKey) { rememberSeat(settings, roomCode, settings.resumeKey, roomPublic, false); void persist(); }
  if (reconnecting && !wasJoined) { sessionAttempting = false; sessionAttemptId++; sessionConnected = false; showOffline(); return; }
  if (wasJoined && settings.resumeKey) {
    // 화면은 그대로 두고(멤버·채팅 유지) 연결 끊김 팝업을 띄운 채 같은 자리로 다시 연결한다.
    clearSpeaking(); closeMemberMenu();
    sessionAttempting = false; sessionAttemptId++; sessionConnected = false; sessionJoined = false;
    profileData = null; leaveDialogOpen = false; chatDialogOpen = false; publicDialogOpen = false; optionsOpen = false; mutePopupOpen = false;
    reconnecting = true; showOffline(); return;
  }
  sessionVolumes.clear();
  sessionAttempting = false; sessionAttemptId++; sessionConnected = false; sessionJoined = false; sessionMembers = []; shownMembers.clear(); mySlot = -1; roomPublic = false; roomChat = false; chatLog = []; chatDialogOpen = false; chatDraft = ""; roomHost = -1; optionsOpen = false; mutePopupOpen = false;
  syncSoundState();
  if (view === "session") { view = "home"; render(); }
  if (wasJoined) showToast("서버 연결이 종료되었습니다.");
  else notify(`구름 서버 연결 실패: ${String(reason || "연결이 종료되었습니다.")}`);
}

function leaveSession(keepSeat = false) {
  diagnosticLog(`session: leaving (joined=${sessionJoined}, keepSeat=${keepSeat})`);
  if (sessionJoined && settings.resumeKey && settings.resumeCode === roomCode) {
    rememberSeat(settings, roomCode, settings.resumeKey, roomPublic);
    void persist();
  }
  // 정상적으로 나가면 서버가 5분 동안 자리를 오프라인으로 남겨 두므로, 그 안에 같은 코드로 들어오면 같은 자리로 돌아온다.
  if (keepSeat && sessionJoined && settings.resumeCode && settings.resumeKey) { settings.leftAt = Date.now(); settings.roomTicket = null; void persist(); }
  else clearResume();
  if (reconnecting) clearOffline();
  profileData = null; sleeping = false; sessionVolumes.clear();
  clearTimeout(profileTimer); closeMemberMenu();
  clearTimeout(roomAckTimer); clearSpeaking();
  sessionAttempting = false; sessionAttemptId++;
  syncSoundState();
  const leave = sessionJoined;
  sessionDisconnect = sessionDisconnect.then(() => invoke("disconnect_session", { leave })).catch(error => diagnosticLog(`session disconnect failed: ${String(error)}`));
  sessionConnected = false; sessionJoined = false; sessionMembers = []; shownMembers.clear(); mySlot = -1; roomPublic = false; roomChat = false; chatLockAt = 0; clearTimeout(chatLockTimer); chatLog = []; chatDialogOpen = false; publicDialogOpen = false; chatDraft = ""; roomHost = -1; optionsOpen = false; mutePopupOpen = false; view = "home"; render();
  syncSoundState();
}

function receiveSoundEvents(data, played = false) {
  const bytes = new Uint8Array(data);
  for (let i = 0; i + 2 < bytes.length; i += 3) {
    recordRecentInput(bytes[i]);
    const sender = sessionMembers.find(member => member.slot === bytes[i]);
    if (sender && isMuted(sender)) continue;
    flashSpeaking(bytes[i]);
    if (played) continue; // 소리는 Rust가 이미 재생했다.
    if (bytes[i] === mySlot && (!settings.listenSelf || settings.muteOthers)) continue;
    if (bytes[i] !== mySlot && settings.muteOthers) continue;
    if (settings.muteOnIdle && sleeping) continue;
    playSound(bytes[i] === mySlot ? "local" : bytes[i], bytes[i + 1], bytes[i + 2]);
  }
}

function soundKindName(kind) {
  return kind === 49 ? "alpha_fallback" : ({ 0:"left",1:"middle",2:"wheel",3:"right",4:"side_back",5:"side_forward",8:"left_release",9:"middle_release",10:"right_release",11:"left_hold",12:"middle_hold",13:"right_hold",16:"key_normal",17:"mod_tab",18:"mod_caps",19:"mod_shift_hold",20:"mod_ctrl_hold",21:"mod_alt_hold",22:"mod_enter",23:"mod_escape",24:"mod_shift",25:"mod_ctrl",26:"mod_alt",32:"pen_tap",33:"pen_stroke",40:"alpha_R1",41:"alpha_R2",42:"alpha_R3",43:"alpha_R4",44:"mod_space",45:"mod_backspace",46:"mod_shift_release",47:"mod_ctrl_release",48:"mod_alt_release" })[kind];
}

function playSound(slot, kind, velocity) {
  if (settings.muteOnIdle && sleeping) return;
  let name = soundKindName(kind); if (!name) return;
  const local = slot === "local";
  const category = name === "alpha_fallback" || (kind >= 40 && kind <= 49) ? "Key" : kind < 16 ? "Mouse" : kind < 32 ? "Key" : "Pen";
  const pack = local || settings.othersUseMySounds
    ? (category === "Mouse" ? settings.mouseSound : category === "Key" ? settings.keyboardSound : settings.tabletSound)
    : (sessionMembers.find(member => member.slot === slot)?.[category === "Mouse" ? "mouse" : category === "Key" ? "key" : "pen"] || defaultSoundPack(category));
  const packInfo = (soundPacks[category] || []).find(candidate => candidate.id === pack);
  const packId = packInfo?.id || pack;
  const folder = DEVICE_FOLDERS[category];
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
      if (match.length) inputLog(`hold/release pair incomplete; using base sound: ${name} -> ${baseName}`, `sound-fallback-${name}`, 1000);
    }
  }
  if (!match.length && (name === "alpha_fallback" || /^alpha_R[1-4]$/.test(name))) {
    const rows = ["alpha_R1", "alpha_R2", "alpha_R3"].sort(() => Math.random() - 0.5);
    if (name !== "alpha_fallback") rows.splice(rows.indexOf(name), 1);
    for (const row of rows) {
      match = matchesStem(`${pack}_${row}`);
      if (match.length) { inputLog(`alpha sound fallback: ${name} -> ${row}`, `alpha-fallback-${name}`, 1000); name = row; break; }
    }
  }
  if (!match.length) {
    diagnosticLog(`sound missing: category=${category}, pack=${pack}, kind=${name}, directory=${expectedDirectory}`, `sound-missing-${category}-${name}`, 2000);
    return;
  }
  const variants = match.sort(([a], [b]) => a.localeCompare(b));
  const url = variants[Math.floor(Math.random() * variants.length)][1];
  const assetLabel = url.startsWith("data:") ? "embedded-audio" : url;
  const deviceVolume = category === "Key" ? settings.keyboardVolume : category === "Mouse" ? settings.mouseVolume : settings.tabletVolume;
  const senderVolume = local ? 1 : userVolume(sessionMembers.find(member => member.slot === slot)) / 100;
  const gainValue = Math.max(0, Math.min(1, settings.volume / 100 * deviceVolume / 100 * senderVolume * (velocity / 255)));
  const placement = placementFor(slot);
  inputLog(`sound requested: kind=${name}, pack=${pack}, file=${assetLabel}, native=${nativeAudio}`, `sound-request-${name}`, 100);
  if (nativeAudio) {
    invoke("play_sound", { url, gain: gainValue, ...(placement || {}) }).catch(error => {
      const reason = String(error?.message || error);
      diagnosticLog(`native playback failed: ${reason}`, "native-playback-failed", 2000);
      if (reason.includes("asset_not_found")) nativeAudio = false;
      playWebAudio(url, gainValue, name, placement);
    });
    return;
  }
  playWebAudio(url, gainValue, name, placement);
}

function playWebAudio(url, gainValue, name, placement) {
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
    gain.gain.value = gainValue;
    source.connect(gain);
    if (placement) {
      const splitLeft = audioContext.createGain(); splitLeft.gain.value = placement.left;
      const splitRight = audioContext.createGain(); splitRight.gain.value = placement.right;
      const merger = audioContext.createChannelMerger(2);
      gain.channelCount = 1; gain.channelCountMode = "explicit";
      let tail = gain;
      if (placement.eq) {
        const filter = audioContext.createBiquadFilter();
        filter.type = "lowpass";
        filter.frequency.value = 18000 * Math.pow(5500 / 18000, placement.depth);
        gain.connect(filter);
        tail = filter;
      }
      tail.connect(splitLeft); tail.connect(splitRight);
      splitLeft.connect(merger, 0, 0); splitRight.connect(merger, 0, 1);
      merger.connect(audioContext.destination);
    } else {
      gain.connect(audioContext.destination);
    }
    source.start();
    inputLog(`sound playback started: kind=${name}, gain=${gainValue.toFixed(3)}`, `sound-start-${name}`, 100);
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
      const { kind, velocity, soundDone, sendDone } = event.payload || {};
      if (!Number.isInteger(kind)) return;
      if (settings.inputLogEnabled) inputLog(`frontend received global input: kind=${kind}; listenSelf=${settings.listenSelf}; sessionConnected=${sessionConnected}; focused=${document.hasFocus()}; visibility=${document.visibilityState}`, `frontend-input-${kind}`, 100);
      // 소리 재생과 서버 전송은 Rust가 먼저 처리했다. (soundDone/sendDone) 아직 못 맡는 상황이면 예전처럼 여기서 처리한다.
      if (settings.listenSelf && !settings.muteOthers && !soundDone) playSound("local", kind, velocity || 255);
      if (!sessionConnected) return;
      const now = Date.now(); if (now - lastInputSent < 100) return;
      lastInputSent = now;
      if (sessionJoined) flashSpeaking(mySlot);
      if (sendDone) return;
      void invoke("send_session_binary", { data: [kind, velocity || 255] }).catch(error => console.error(error));
    });
    await listen("presence", event => setSleeping(event.payload?.sleeping === true));
    // 서버 연결 확인과 업데이트 확인은 Rust가 주기적으로 하고, 알릴 일이 생겼을 때만 이벤트로 알려 준다.
    await listen("server-unreachable", () => {
      if (offline || view === "session" || sessionAttempting || offlineBusy) return;
      diagnosticLog("offline: server health check failed (reported by backend)");
      showOffline();
    });
    await listen("update-info", event => applyUpdateInfo(event.payload));
    await listen("update-state", event => applyUpdateState(event.payload));
    await listen("global-input-error", event => {
      diagnosticLog(`global input hook error: ${String(event.payload || "unknown")}`);
      showToast(`전역 입력 감지를 시작하지 못했습니다. ${String(event.payload || "")}`);
    });
    await listen("session-message", event => dispatchSessionEvent("message", event.payload));
    await listen("session-binary", event => dispatchSessionEvent("binary", event.payload));
    await listen("session-closed", event => dispatchSessionEvent("closed", event.payload));
    diagnosticLog("frontend input and session event listeners installed");
  } catch (error) {
    console.error("전역 입력 감지 연결 실패", error);
    diagnosticLog(`frontend event listener installation failed: ${String(error)}`);
  }
}

function dispatchSessionEvent(type, payload) {
  if (payload?.connectionId !== sessionAttemptId) return;
  if (sessionAttempting) { pendingSessionEvents.push({ type, payload }); return; }
  if (type === "message") handleSessionMessage(payload.text || "", payload.notified === true, payload.toasted === true);
  else if (type === "binary") receiveSoundEvents(payload.data || [], payload.played === true);
  else if (type === "closed") handleSessionClosed(payload.reason);
}

function bindSettings() {
  bindBuildHashTip();
  document.querySelector("#version-btn")?.addEventListener("click", () => {
    changelogDialog = { entries: loadChangelog(), index: 0 }; // 설정에서 열면 최신 버전부터 보여 준다.
    render();
  });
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
    content.classList.toggle("has-top-overflow", content.scrollTop > 1);
    content.classList.toggle("has-bottom-overflow", content.scrollTop < maxScroll - 1);
    fades.classList.toggle("has-bottom-overflow", content.scrollTop < maxScroll - 1);
    const thumbHeight = Math.max(28, scrollbar.clientHeight * content.clientHeight / Math.max(content.scrollHeight, 1));
    const travel = scrollbar.clientHeight - thumbHeight;
    const top = maxScroll === 0 ? 0 : travel * content.scrollTop / maxScroll;
    thumb.style.height = `${thumbHeight}px`;
    thumb.style.transform = `translateY(${top}px)`;
  };
  const updateBalanceState = () => {
    const enabled = !!settings.channelBalanceEnabled;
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
  fitSettingsHeight();
  updateThumb();
  updateBalanceState();
  document.querySelectorAll("[data-tab]").forEach(button => button.addEventListener("click", () => { settingsTab = button.dataset.tab; settingsScrollReset = true; emojiPickerOpen = false; render(); }));
  document.querySelectorAll("[data-notify]").forEach(input => input.addEventListener("change", () => {
    settings.notificationSounds = { ...(settings.notificationSounds || {}), [input.dataset.notify]: input.checked };
    void persist();
  }));
  document.querySelectorAll("[data-preview]").forEach(button => button.addEventListener("click", async () => {
    await unlockAudio();
    playNotification(button.dataset.preview, true);
  }));
  document.querySelectorAll("[data-pref]").forEach(input => input.addEventListener("input", () => {
    settings[input.dataset.pref] = input.type === "checkbox" ? input.checked : input.type === "range" ? Number(input.value) : input.value;
    if (input.dataset.pref === "channelBalance") {
      document.querySelector(".balance-title b").textContent = balanceLabel();
      input.closest(".balance-slider")?.style.setProperty("--ratio", String((settings.channelBalance-BALANCE_MIN)/(BALANCE_MAX-BALANCE_MIN)));
    }
    if (input.dataset.pref === "channelBalanceEnabled") { updateBalanceState(); document.querySelector(".balance-title b").textContent = balanceLabel(); }
    if (input.dataset.pref === "use24h") refreshChatList();
    if (input.type === "range" && input.dataset.pref !== "channelBalance") input.style.setProperty("--percent", `${(Number(input.value) - (Number(input.min) || 0)) / Math.max(1, (Number(input.max) || 100) - (Number(input.min) || 0)) * 100}%`);
    if (input.dataset.pref === "chatScale") resizeStage();
    syncSoundState();
    const output = document.querySelector(`[data-volume-for="${input.dataset.pref}"]`);
    if (output) { output.textContent = `${input.value}%`; positionVolumeTooltip(input, output); }
  }));
  document.querySelectorAll("[data-pref]").forEach(input => input.addEventListener("change", async () => {
    if (input.dataset.pref === "listenSelf") {
      diagnosticLog(`listen-self preference changed: ${input.checked}`);
      if (input.checked) await unlockAudio();
    }
    await persist();
    if (input.dataset.pref === "systemTheme") { applyTheme(); render(); }
    if (input.dataset.pref === "logEnabled") {
      try { await invoke("set_logging", { enabled: settings.logEnabled }); } catch (error) { console.error(error); }
      diagnosticLog("logging enabled");
      render();
    }
    if (input.dataset.pref === "inputLogEnabled") {
      try { await invoke("set_input_logging", { enabled: settings.inputLogEnabled }); } catch (error) { console.error(error); }
      diagnosticLog(`input logging ${settings.inputLogEnabled ? "enabled" : "disabled"}`);
    }
    if (input.dataset.pref === "chatTrayNotify" || input.dataset.pref === "chatTaskbarFlash") syncChatAlerts();
    if (input.dataset.pref === "startWithSystem") {
      try { await invoke("set_start_with_system", { enabled: settings.startWithSystem }); } catch (error) {
        console.error(error);
        settings.startWithSystem = !settings.startWithSystem;
        input.checked = settings.startWithSystem;
        await persist();
        showToast("시스템과 함께 자동 실행 설정을 바꾸지 못했어요.");
      }
    }
    if (input.dataset.pref === "minimizeToTray") {
      try { await invoke("set_minimize_to_tray", { enabled: settings.minimizeToTray }); } catch (error) { console.error(error); }
      if (IS_MAC) render(); // "앱을 닫으면 메뉴 막대에서만 표시" 줄은 메뉴 막대 표시가 켜져 있을 때만 보인다.
    }
    if (input.dataset.pref === "menuBarOnlyOnClose") {
      try { await invoke("set_menu_bar_only_on_close", { enabled: settings.menuBarOnlyOnClose }); } catch (error) { console.error(error); }
    }
    if (input.dataset.pref === "sleepOnMinimize") {
      try { await invoke("set_sleep_on_minimize", { enabled: settings.sleepOnMinimize }); } catch (error) { console.error(error); }
    }
    if (input.dataset.pref === "randomAlphaRows") {
      try { await invoke("set_random_alpha_rows", { enabled: settings.randomAlphaRows }); } catch (error) { console.error(error); }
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
  document.querySelector("#reset-settings")?.addEventListener("click", () => { resetDialogOpen = true; render(); });
  document.querySelector("#confirm-reset")?.addEventListener("click", () => { resetDialogOpen = false; void resetAllSettings(); });
  document.querySelector("#cancel-reset")?.addEventListener("click", () => { resetDialogOpen = false; render(); });
  document.querySelector("#change-nickname")?.addEventListener("click", () => {
    settingsOpen = false; showPrompt("nickname", settings.nickname || "", "", true); promptFromSettings = true;
  });
  document.querySelector("#pick-emoji")?.addEventListener("click", () => { emojiPickerOpen = true; render(); });
  document.querySelector("#change-handle")?.addEventListener("click", () => {
    settingsOpen = false; showPrompt("handle", settings.handle || "", "", true); promptFromSettings = true;
  });
  document.querySelector("#logout")?.addEventListener("click", () => { accountDialog = "logout"; render(); });
  document.querySelector("#account-cancel")?.addEventListener("click", () => { accountDialog = ""; render(); });
  document.querySelector("#account-confirm")?.addEventListener("click", async () => {
    const action = accountDialog; accountDialog = "";
    if (action === "logout") {
      if (view === "session") leaveSession();
      clearChatCache();
      if (settings.token) { try { await callApi("POST", "api/logout"); } catch (error) { console.error(error); } }
      settings.username = null; settings.token = null; settings.nickname = ""; settings.handle = null; settings.isGuest = false;
      settings.seatReturns = []; clearResume();
      settingsOpen = false; await persist(); showPrompt("username");
    } else {
      if (view === "session") leaveSession();
      settingsOpen = false;
      if (action === "changeHandle") showPrompt("handle", settings.handle || "", "", true);
      else showPrompt("nickname", settings.nickname || "", "", true);
    }
  });
}

// 탭마다 내용 길이가 다르므로, 스크롤 영역 높이를 실제 내용(가장 아래 요소)에 맞춘다.
function fitSettingsHeight() {
  const inner = document.querySelector(".settings-inner");
  if (!inner) return;
  let bottom = 0;
  for (const child of inner.children) bottom = Math.max(bottom, child.offsetTop + child.offsetHeight);
  inner.style.height = `${bottom + SETTINGS_BOTTOM_PAD}px`;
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
      if (dropdown.classList.contains("disabled")) return;
      if (dropdown.classList.contains("open")) { closeDropdowns(); return; }
      closeDropdowns(dropdown);
      if (key === "speakerDevice") {
        await loadAudioDevices();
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
      settings[key] = key === "idleMinutes" ? Number(item.dataset.value) : item.dataset.value;
      if (key === "speakerDevice") {
        settings.speakerDevice = item.dataset.value || null;
        settings.speakerDeviceName = settings.speakerDevice ? item.textContent : null;
      }
      list.querySelectorAll("li").forEach(li => li.classList.toggle("selected", li === item));
      button.querySelector("span").textContent = item.textContent;
      closeDropdowns();
      await persist();
      if (key === "speakerDevice") await applyAudioOutput(settings.speakerDevice || "");
      if (key === "theme" || key === "lightTheme" || key === "darkTheme") applyTheme();
    });
  });
  document.querySelector("#settings-overlay").addEventListener("pointerdown", event => { if (!event.target.closest(".dropdown")) closeDropdowns(); });
}

function fillSpeakerList(dropdown) {
  const list = dropdown.querySelector(".dd-list");
  const current = settings.speakerDevice || "";
  const choices = [["", "기본 출력 장치"], ...audioDevices.map(device => [device.deviceId, device.label])];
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

  if (sessionJoined && roomCode) {
    settings.resumeCode = roomCode;
    settings.leftAt = Date.now();
    await persist();
  }

  updateStatus = "downloading";
  updateProgress = 0;
  refreshUpdatePopup();
  // 팝업이 뜬 뒤 서버의 파일이 바뀌었을 수 있으므로, 받기 전에 매번 서버의 최신 정보(주소, 해시)를 다시 읽는다.
  // 받는 도중 파일이 또 바뀌어 해시가 맞지 않으면 한 번 더 최신 정보로 다시 시도한다.
  let lastError = null;
  for (let attempt = 0; attempt < 2; attempt++) {
    const latest = await fetchUpdateInfo();
    if (latest === false) {
      updateInfo = null; updateStatus = "idle"; refreshUpdatePopup();
      showToast("이미 최신 버전이에요.");
      return;
    }
    if (latest) updateInfo = latest;
    try {
      await invoke("apply_update", { info: updateInfo });
      return;
    } catch (error) {
      lastError = error;
      diagnosticLog(`update failed (attempt ${attempt + 1}): ${String(error)}`);
      if (!String(error?.message || error).includes("sha256_mismatch")) break;
    }
  }
  updateStatus = "error";
  refreshUpdatePopup();
  showToast(`업데이트에 실패했습니다. (${String(lastError?.message || lastError)})`);
}

// 서버의 최신 업데이트 정보. 새 버전이 없으면 false, 확인하지 못했으면 null을 돌려준다.
async function fetchUpdateInfo() {
  try {
    const info = await invoke("check_update", { serverUrl: settings.serverUrl });
    return info || false;
  } catch (error) {
    diagnosticLog(`update check failed: ${String(error)}`);
    return null;
  }
}

// 새 업데이트 정보를 받았을 때(시작할 때 직접 확인하거나, Rust가 1시간마다 확인해서 알려 줄 때) 팝업을 갱신한다.
function applyUpdateInfo(info) {
  if (updateStatus === "downloading") return;
  if (info && (!updateInfo || updateInfo.version !== info.version || updateInfo.sha256 !== info.sha256)) {
    updateInfo = info; updateStatus = "idle"; refreshUpdatePopup();
  }
}

// 앱을 켤 때 Rust가 시작한 자동 업데이트의 상태. 받는 중이면 진행 팝업을, 실패했거나 이전 업데이트가 실패했으면 다시 시도 팝업을 띄운다.
function applyUpdateState(state) {
  if (!state?.info) return;
  updateInfo = state.info;
  updateStatus = state.status === "downloading" ? "downloading" : "error";
  updateProgress = 0;
  refreshUpdatePopup();
  if (updateStatus === "error" && state.error && state.error !== "update_failed") showToast(`업데이트에 실패했습니다. (${state.error})`);
}

async function checkForUpdate() {
  if (buildHash || updateStatus === "downloading") return;
  try {
    applyUpdateInfo(await invoke("check_update", { serverUrl: settings.serverUrl }));
  } catch (error) { diagnosticLog(`update check failed: ${String(error)}`); }
}


// 일반·hold·release 소리가 사운드팩에 모두 있는 입력은 짧게 누르면 일반 소리, 오래 누르면 hold/release 소리를 낸다.
// 어떤 입력이 그런지는 선택한 사운드팩에 따라 달라지므로 바뀔 때마다 네이티브 쪽에 알려 준다.
// 새 입력(예: 휠)은 여기에 한 줄 추가하고, 네이티브 쪽에서 같은 소리 번호로 click_press/click_release를 부르면 된다.
const SPLIT_INPUTS = [
  { kind: 0, category: "Mouse", stem: "left" }, { kind: 1, category: "Mouse", stem: "middle" }, { kind: 3, category: "Mouse", stem: "right" },
  { kind: 24, category: "Key", stem: "mod_shift" }, { kind: 25, category: "Key", stem: "mod_ctrl" }, { kind: 26, category: "Key", stem: "mod_alt" },
];
let splitClicksKey = null;
function packHasSound(category, packId, stem) {
  const info = (soundPacks[category] || []).find(candidate => candidate.id === packId);
  if (!info) return false;
  const directory = `/sounds/${DEVICE_FOLDERS[category]}/${info.folder}/`.toLowerCase();
  const stemPattern = new RegExp(`^${packId.toLowerCase()}_${stem}(_\\d+)?\\.wav$`);
  return Object.keys(soundAssetUrls).some(path => {
    const normalized = path.replaceAll("\\", "/").toLowerCase();
    return normalized.includes(directory) && stemPattern.test(normalized.split("/").pop());
  });
}
async function syncSplitClicks() {
  const packFor = category => category === "Mouse" ? settings.mouseSound : settings.keyboardSound;
  const kinds = SPLIT_INPUTS.filter(({ category, stem }) => {
    const pack = packFor(category);
    return packHasSound(category, pack, stem) && packHasSound(category, pack, `${stem}_hold`) && packHasSound(category, pack, `${stem}_release`);
  }).map(({ kind }) => kind);
  const key = kinds.join(",");
  if (key === splitClicksKey) return;
  splitClicksKey = key;
  try { await invoke("set_split_clicks", { kinds }); } catch (error) { splitClicksKey = null; console.error(error); }
}

async function persist() {
  try { await invoke("save_settings", { settings }); } catch (error) { console.error(error); }
  void syncSplitClicks();
  syncSoundState();
}

// 입력 소리는 Rust가 WebView를 거치지 않고 바로 고르고 재생한다. 그러려면 Rust가 소리 목록(카탈로그)과 현재 상태를 알고 있어야 한다.
// 카탈로그는 시작할 때 한 번, 상태(설정, 참가자 목록, 음소거와 사용자별 음량, 자리)는 바뀔 때마다 보낸다.
function sendSoundCatalog() {
  const files = Object.entries(soundAssetUrls).map(([path, url]) => ({ path, url }));
  const packs = Object.fromEntries(Object.entries(soundPacks).map(([category, list]) => [category, list.map(({ id, folder }) => ({ id, folder }))]));
  const defaults = Object.fromEntries(Object.keys(soundPacks).map(category => [category, defaultSoundPack(category)]));
  const notifications = Object.fromEntries(notificationSounds.map(item => [item.id, item.url]));
  return invoke("set_sound_catalog", { catalog: { files, packs, defaults, notifications } }).catch(error => diagnosticLog(`sound catalog failed: ${String(error)}`));
}

let soundStateQueued = false;
function syncSoundState() {
  if (soundStateQueued) return;
  soundStateQueued = true;
  queueMicrotask(() => {
    soundStateQueued = false;
    const members = sessionJoined ? sessionMembers.map(member => ({
      slot: member.slot, key: member.key || null, mouse: member.mouse || null, pen: member.pen || null,
      volume: userVolume(member), seat: seatBySlot.has(member.slot) ? seatBySlot.get(member.slot) : null,
    })) : [];
    const state = {
      mySlot, listenSelf: !!settings.listenSelf, othersUseMySounds: !!settings.othersUseMySounds, spatialAudio: !!settings.spatialAudio,
      channelBalanceEnabled: !!settings.channelBalanceEnabled, channelBalance: Number(settings.channelBalance) || 60,
      volume: Number(settings.volume) || 0, keyboardVolume: Number(settings.keyboardVolume) || 0, mouseVolume: Number(settings.mouseVolume) || 0, tabletVolume: Number(settings.tabletVolume) || 0,
      keyboardSound: settings.keyboardSound || "", mouseSound: settings.mouseSound || "", tabletSound: settings.tabletSound || "",
      joined: !!sessionJoined, idleMinutes: sleepAfterMs() / 60000, members,
      emoji: settings.emoji || DEFAULT_EMOJI,
      muteOthers: !!settings.muteOthers,
      muteOnIdle: !!settings.muteOnIdle,
      muteNotifications: !!settings.muteNotificationsOnMute,
      notificationSounds: settings.notificationSounds || {}, serverUrl: settings.serverUrl || "",
    };
    void invoke("set_sound_state", { state }).catch(() => {});
  });
}

async function loadAudioDevices() {
  try {
    const devices = await invoke("list_output_devices");
    audioDevices = devices.map(device => ({ deviceId: device.id, label: device.name }));
    if (settings.speakerDevice && !audioDevices.some(device => device.deviceId === settings.speakerDevice)) {
      audioDevices.unshift({ deviceId: settings.speakerDevice, label: settings.speakerDeviceName || "현재 선택된 출력 장치" });
    }
  } catch (error) { console.warn("오디오 출력 장치 목록을 읽지 못했습니다.", error); }
}

async function unlockAudio() {
  if (nativeAudio) return;
  try {
    if (!audioContext) audioContext = new AudioContext();
    if (audioContext.state === "suspended") await audioContext.resume();
    diagnosticLog(`audio unlocked by user gesture; context=${audioContext.state}`);
  } catch (error) {
    console.error("오디오를 시작하지 못했습니다.", error);
    diagnosticLog(`audio unlock failed: ${String(error)}`);
  }
}

// 설정 창의 모든 값을 기본값으로 되돌리고, 앱 내부(트레이, 로그, 소리 출력 등)에도 바로 반영한다.
async function resetAllSettings() {
  Object.assign(settings, defaultPreferences());
  applyTheme();
  const effects = [["set_logging", false], ["set_input_logging", false], ["set_start_with_system", false], ["set_minimize_to_tray", true], ["set_menu_bar_only_on_close", false], ["set_sleep_on_minimize", true], ["set_random_alpha_rows", true]];
  for (const [command, enabled] of effects) {
    try { await invoke(command, { enabled }); } catch (error) { console.error(error); }
  }
  syncChatAlerts();
  await applyAudioOutput("");
  sendSounds();
  await persist();
  render();
}

async function applyAudioOutput(deviceId, showErrors = true) {
  try {
    nativeAudio = await invoke("set_output_device", { name: deviceId || null });
    if (!nativeAudio && showErrors) showToast("선택한 출력 장치로 소리를 내보내지 못했습니다.");
    return nativeAudio;
  } catch (error) {
    nativeAudio = false;
    console.error("오디오 출력 장치 변경 실패", error);
    if (showErrors) showToast("선택한 출력 장치로 소리를 내보내지 못했습니다.");
    return false;
  }
}
let changelogDialog = null;
let changelogCleanup = null;

function loadChangelog() {
  const raw = Object.values(changelogFiles)[0];
  if (!raw) return [];
  try {
    const data = parseYamlLite(raw);
    return Array.isArray(data?.changelog) ? data.changelog.filter(entry => entry && typeof entry === "object") : [];
  } catch (error) { console.warn(error); return []; }
}

function bindChangelogDialog() {
  if (!changelogDialog) return;
  changelogCleanup = bindChangelogViewer(changelogDialog, () => {
    changelogDialog = null;
    render();
    document.querySelector("#version-btn")?.focus({ preventScroll: true });
  });
}

function escapeHtml(value) { return String(value).replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c])); }

async function initialize() {
  try {
    const path = await invoke("get_diagnostic_log_path");
    diagnosticLog(`diagnostic logging active; file=${path}`);
  } catch (error) { console.warn("진단 로그 위치를 확인하지 못했습니다.", error); }
  await installGlobalInputListener();
  try { appVersion = await invoke("app_version"); } catch (error) { console.warn(error); }
  try { buildInfo = await invoke("app_build"); buildHash = buildInfo?.hash || ""; } catch (error) { console.warn(error); }
  mountDevBadge();
  try {
    await listen("update-progress", event => {
      const { received = 0, total = 0 } = event.payload || {};
      updateProgress = total > 0 ? Math.min(100, Math.floor(received * 100 / total)) : 0;
      const label = document.querySelector("#update-text");
      if (label && updateStatus === "downloading") label.textContent = updateProgress >= 100 ? "설치하고 다시 시작하는 중..." : `업데이트 받는 중... ${updateProgress}%`;
    });
  } catch (error) { console.warn(error); }
  try { settings = { ...initialSettings, ...await invoke("load_settings") }; } catch (error) { console.error(error); }
  // 예전 버전이 settings.json에 저장하던 안내 기록을 옮긴다.
  let migratedNotices = false;
  for (const [legacy, name] of [["publicNoticeSeen", "public"], ["chatNoticeSeen", "chat"], ["pinTipSeen", "pinTip"]]) {
    if (!(legacy in settings)) continue;
    if (settings[legacy]) markNoticeSeen(name);
    delete settings[legacy];
    migratedNotices = true;
  }
  // 예전 버전의 음소거 목록은 사용자 음량 0%로 옮긴다.
  if (settings.mutedUsers?.length) {
    settings.userVolumes = { ...(settings.userVolumes || {}), ...Object.fromEntries(settings.mutedUsers.map(uid => [uid, 0])) };
    migratedNotices = true;
  }
  delete settings.mutedUsers;
  if (migratedNotices) await persist();
  returnSeats(settings);
  if (settings.leftAt && settings.resumeCode && settings.resumeKey && !findReturnSeat(settings, settings.resumeCode)) {
    // Migrate a still-valid return key from older clients without extending its grace period.
    if (Date.now() - settings.leftAt < LEFT_GRACE_MS) rememberSeat(settings, settings.resumeCode, settings.resumeKey, false, true, settings.leftAt);
  }
  migrateLegacyChatCache();
  void applyMinWindowSize();
  if (settings.channelBalance === 50 && !settings.channelBalanceEnabled) settings.channelBalance = 60;
  settings.channelBalance = Math.max(BALANCE_MIN, Math.min(BALANCE_MAX, Number(settings.channelBalance) || 60));
  applyTheme();
  // 시스템의 라이트/다크 모드가 바뀌면 "시스템 연동 테마"를 켠 경우에 바로 따라간다.
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", () => { if (settings.systemTheme) applyTheme(); });
  // Rust가 입력 소리를 직접 처리하도록 소리 목록과 현재 상태를 알려 준다.
  void sendSoundCatalog().then(syncSoundState);
  document.addEventListener("pointerdown", () => {
    if (settings.listenSelf) void unlockAudio();
  }, { once: true, capture: true });
  if (/^[0-9a-f]{32,}$/i.test(settings.speakerDevice || "")) { settings.speakerDevice = null; settings.speakerDeviceName = null; await persist(); }
  await loadAudioDevices();
  await applyAudioOutput(settings.speakerDevice || "", false);
  if (!settings.serverUrl) settings.serverUrl = initialSettings.serverUrl;
  let correctedSoundPacks = false;
  if (!soundPackHasAudio("Key", settings.keyboardSound)) { settings.keyboardSound = defaultSoundPack("Key"); correctedSoundPacks = true; }
  if (!soundPackHasAudio("Mouse", settings.mouseSound)) { settings.mouseSound = defaultSoundPack("Mouse"); correctedSoundPacks = true; }
  if (!soundPackHasAudio("Pen", settings.tabletSound)) { settings.tabletSound = defaultSoundPack("Pen"); correctedSoundPacks = true; }
  if (correctedSoundPacks) await persist();
  try { await invoke("set_minimize_to_tray", { enabled: settings.minimizeToTray }); } catch (error) { console.error(error); }
  // 앱 경로가 바뀌었을 수 있으므로(업데이트) 켜져 있으면 등록을 다시 맞춘다.
  if (settings.startWithSystem) invoke("set_start_with_system", { enabled: true }).catch(() => {});
  syncChatAlerts();
  setTimeout(() => { void ensureChatIcons(); }, 3000);
  try { await invoke("set_sleep_on_minimize", { enabled: settings.sleepOnMinimize !== false }); } catch (error) { console.error(error); }
  try { await invoke("set_random_alpha_rows", { enabled: !!settings.randomAlphaRows }); } catch (error) { console.error(error); }
  void syncSplitClicks();
  const seenVersion = settings.lastSeenVersion;
  const updated = seenVersion ? seenVersion !== appVersion : !!(settings.nickname?.trim() || settings.token);
  if (seenVersion !== appVersion) { settings.lastSeenVersion = appVersion; await persist(); }
  if (updated) {
    // 업데이트 후 처음 켰을 때도 설정에서 여는 것과 같은 팝업을 쓰고, 지금 버전의 변경사항부터 보여 준다.
    const all = loadChangelog();
    const current = launchChangelogEntries(all, appVersion)[0];
    if (current) changelogDialog = { entries: all, index: all.indexOf(current) };
  }
  if (settings.resumeCode && settings.resumeKey && leftSeatValid()) {
    const success = await resumeSession();
    if (success) return;
  }
  await startFlow();
}

async function serverReachable() {
  try { return await invoke("ping_server", { serverUrl: settings.serverUrl }); }
  catch (error) { return false; }
}

// 구름 안에서 끊겼다면 더 자주 다시 시도한다.
function offlineRetrySeconds() { return reconnecting ? 3 : 5; }


function clearOffline() {
  const wasShown = offline;
  offline = false; reconnecting = false;
  clearInterval(offlineTimer); offlineTimer = null;
  if (wasShown) document.querySelector(".offline-backdrop")?.remove();
}

// 현재 화면 위에 닫을 수 없는 연결 끊김 팝업을 띄우고, 서버에 다시 연결될 때까지 재시도한다.
// 구름 안에서 끊겼다면 같은 구름(서버가 다시 켜졌다면 입장권으로 다시 만든 구름)에 들어간 뒤에야 팝업이 닫힌다.
function showOffline() {
  const wasShown = offline;
  offline = true;
  offlineRemaining = offlineRetrySeconds();
  if (!wasShown) {
    diagnosticLog(`offline: showing connection lost popup (view=${view}, reconnecting=${reconnecting})`);
    closeMemberMenu();
    render();
  }
  if (offlineTimer) return;
  offlineTimer = setInterval(async () => {
    if (!offline) { clearInterval(offlineTimer); offlineTimer = null; return; }
    if (offlineBusy || sessionAttempting) return;
    offlineRemaining = Math.max(0, offlineRemaining - 1);
    if (offlineRemaining > 0) return;
    offlineBusy = true;
    try {
      const reachable = await serverReachable().catch(() => false);
      if (!offline) return;
      offlineRemaining = offlineRetrySeconds();
      if (!reachable) return;
      if (reconnecting) {
        diagnosticLog("offline: server reachable again; resuming the cloud");
        sessionIntent = "resume";
        await connectSession();
      } else {
        diagnosticLog("offline: server reachable again; restarting flow");
        clearOffline();
        render();
        await startFlow();
      }
    } finally { offlineBusy = false; }
  }, 1000);
}

async function startFlow() {
  if (!(await serverReachable())) { showOffline(); return; }
  void checkForUpdate();
  void invoke("update_state").then(applyUpdateState).catch(() => {});
  if (settings.isGuest && settings.nickname) {
    await enterHome(); return;
  }
  if (settings.token) {
    try {
      const me = await callApi("GET", "api/me");
      settings.username = me.username || settings.username;
      settings.nickname = me.nickname || "";
      settings.handle = me.handle || null;
      if (settings.nickname || settings.handle) { await persist(); await enterHome(); return; }
      await persist(); showPrompt("nickname"); return;
    } catch (error) {
      if (String(error).includes("unauthorized") || String(error).includes("http_401")) {
        settings.username = null; settings.token = null; settings.nickname = ""; settings.handle = null; settings.isGuest = false;
        settings.seatReturns = []; clearResume();
        await persist(); showPrompt("username", "", "로그인이 만료되었어요. 다시 로그인해주세요."); return;
      }
      showOffline(); return;
    }
  }
  showPrompt("username");
}
initialize();
