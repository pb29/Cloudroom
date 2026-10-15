const escapeHtml = value => String(value).replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

export const versionKey = value => String(value ?? "").replace(/^v\s*/i, "").split(".").map(part => Number(part) || 0).join(".").replace(/(\.0)+$/, "");
export const changelogFlag = entry => Object.entries(entry).some(([key, value]) => key.toLowerCase() === "showafterlaunch" && value === true);

export function launchChangelogEntries(entries, version) {
  return entries.filter(entry => entry.version && versionKey(entry.version) === versionKey(version) && changelogFlag(entry));
}

export function changelogArticle(entry, index) {
  const heading = [
    entry.tagline ? `<b class="cl-tagline">${escapeHtml(entry.tagline)}</b>` : "",
    entry.date ? `<span class="cl-date">${escapeHtml(entry.date)}</span>` : "",
    entry.version ? `<span class="cl-version">${escapeHtml(String(entry.version).replace(/^v\s*/i, ""))}</span>` : "",
  ].join("");
  const sections = (Array.isArray(entry.versions) ? entry.versions : []).filter(section => section && Array.isArray(section.items) && section.items.length);
  const body = sections.map(section => `<div class="cl-section">${section.number ? `<h3>${escapeHtml(section.number)}</h3>` : ""}<ul>${section.items.map(item => `<li>${escapeHtml(item)}</li>`).join("")}</ul></div>`).join("");
  return `<article class="cl-release" data-index="${index}">${heading ? `<header class="cl-head">${heading}</header>` : ""}<div class="cl-body">${body}</div></article>`;
}

export function changelogMarkup() {
  return `<div class="modal-backdrop" id="changelog-dialog"><section class="modal-card changelog" role="dialog" aria-modal="true" aria-label="패치노트"><button class="cl-close" id="changelog-close" aria-label="패치노트 닫기"><svg viewBox="0 0 36 36" aria-hidden="true"><path d="M12 12 24 24M24 12 12 24"/></svg></button><section class="cl-scroll-wrap"><div class="cl-scroll" id="changelog-scroll" tabindex="0" aria-label="버전별 패치노트"></div><i class="cl-fade cl-fade-top" aria-hidden="true"></i><i class="cl-fade cl-fade-bottom" aria-hidden="true"></i></section><div class="cl-hint cl-hint-up" aria-hidden="true">위로 더 올리면\n최신 변경사항을 표시합니다.</div><div class="cl-hint cl-hint-down" aria-hidden="true">아래로 더 내리면\n이전 변경사항을 표시합니다.</div></section></div>`;
}

// 트랙패드처럼 작은 값이 연속으로 들어오는 스크롤은 이 간격(ms) 안에 이어지면 한 번으로 센다.
export const WHEEL_GAP = 140;
// 이 값 이상으로 한 번에 들어오는 스크롤은 마우스 휠로 보고, 휠 한 칸(100)마다 한 번으로 센다.
export const WHEEL_NOTCH = 100;
const MOUSE_DELTA = 40;
// 끝에서 더 스크롤했을 때 안내가 뜨는 횟수, 안내가 완전히 나타난 뒤 버전이 바뀌는 횟수, 안내 애니메이션 시간(ms).
export const HINT_AT = 5;
export const SWITCH_AFTER = 5;
export const HINT_ANIM = 200;
// 이 시간(ms) 동안 스크롤이 없으면 센 횟수를 지운다.
const IDLE_RESET = 1800;
// 버전이 바뀐 직후 남은 스크롤 이벤트가 바로 다음 버전으로 넘기지 않도록 무시하는 시간(ms).
const SWITCH_COOLDOWN = 500;

export const newOverscroll = () => ({ direction: 0, count: 0, after: 0, shownAt: null, last: -Infinity });

// 끝에서의 스크롤을 세는 순수 로직. 목록 끝에서 더 넘길 수 없는 방향이면 아무 일도 하지 않는다.
// 1단계: 스크롤을 HINT_AT번 하면 안내가 뜬다. 2단계: 안내 애니메이션이 끝난 뒤부터 다시 SWITCH_AFTER번 하면 버전을 옮긴다.
// 반환: { hint: 안내를 띄울 방향(-1 위, 1 아래, 0 없음), go: 버전을 옮길 방향(0이면 옮기지 않음) }
// delta: 이벤트의 스크롤 양(픽셀). 마우스 휠은 이벤트마다 칸 수만큼 세고, 트랙패드는 이어진 스크롤을 한 번으로 센다.
export function overscrollStep(state, direction, now, canGo, atEdge, delta = WHEEL_NOTCH) {
  if (!direction || !canGo || !atEdge) { Object.assign(state, newOverscroll()); return { hint: 0, go: 0 }; }
  if (direction !== state.direction) Object.assign(state, newOverscroll(), { direction });
  const size = Math.abs(delta);
  const inputs = size >= MOUSE_DELTA ? Math.max(1, Math.round(size / WHEEL_NOTCH)) : now - state.last > WHEEL_GAP ? 1 : 0;
  state.last = now;
  if (state.shownAt === null) {
    state.count += inputs;
    if (state.count < HINT_AT) return { hint: 0, go: 0 };
    state.shownAt = now;
    return { hint: direction, go: 0 };
  }
  // 안내가 나타나는 동안의 스크롤은 세지 않는다.
  if (now - state.shownAt < HINT_ANIM) return { hint: direction, go: 0 };
  state.after += inputs;
  if (state.after >= SWITCH_AFTER) { Object.assign(state, newOverscroll()); return { hint: 0, go: direction }; }
  return { hint: direction, go: 0 };
}

// 한 번에 한 버전만 보여 준다. entries[0]이 최신이고, 아래로 넘기면 이전(index+1), 위로 넘기면 최신(index-1) 버전이다.
// 내용이 짧으면 아래는 빈 공간으로 남는다. 끝에서 스크롤을 계속하면 안내가 뜨고, 더 하면 버전이 바뀐다.
export function bindChangelogDialog(state, close) {
  const dialog = document.querySelector("#changelog-dialog");
  const scroll = dialog.querySelector("#changelog-scroll");
  const wrap = dialog.querySelector(".cl-scroll-wrap");
  const hints = { [-1]: dialog.querySelector(".cl-hint-up"), 1: dialog.querySelector(".cl-hint-down") };
  state.index = Math.min(Math.max(0, state.index || 0), Math.max(0, state.entries.length - 1));
  const counter = newOverscroll();
  let idleTimer = 0;
  let ignoreUntil = 0;
  let frame = 0;

  const showHint = direction => { for (const key of [-1, 1]) hints[key].classList.toggle("visible", Number(key) === direction); };
  const resetCount = () => { Object.assign(counter, newOverscroll()); showHint(0); };
  const updateFades = () => {
    frame = 0;
    const head = scroll.querySelector(".cl-head");
    const bounds = scroll.getBoundingClientRect();
    wrap.style.setProperty("--cl-head-bottom", `${head ? Math.max(0, head.getBoundingClientRect().bottom - bounds.top) : 0}px`);
    wrap.classList.toggle("cl-top-overflow", scroll.scrollTop > 1);
    wrap.classList.toggle("cl-bottom-overflow", scroll.scrollTop < scroll.scrollHeight - scroll.clientHeight - 1);
  };
  const scheduleFades = () => { if (!frame) frame = requestAnimationFrame(updateFades); };
  const show = (index, where) => {
    state.index = index;
    const entry = state.entries[index];
    scroll.innerHTML = entry ? changelogArticle(entry, index) : "";
    scroll.scrollTop = where === "bottom" ? scroll.scrollHeight : 0;
    resetCount();
    updateFades();
  };
  const atTop = () => scroll.scrollTop <= 1;
  const atBottom = () => scroll.scrollTop >= scroll.scrollHeight - scroll.clientHeight - 1;

  show(state.index, "top");
  scroll.addEventListener("scroll", scheduleFades, { passive: true });
  dialog.addEventListener("wheel", event => {
    const direction = Math.sign(event.deltaY);
    const now = performance.now();
    if (!direction || now < ignoreUntil) return;
    const canGo = direction > 0 ? state.index < state.entries.length - 1 : state.index > 0;
    // 줄/쪽 단위로 들어오는 값은 픽셀로 바꿔서 센다.
    const delta = event.deltaMode === 1 ? event.deltaY * 33 : event.deltaMode === 2 ? event.deltaY * 600 : event.deltaY;
    const result = overscrollStep(counter, direction, now, canGo, direction > 0 ? atBottom() : atTop(), delta);
    clearTimeout(idleTimer);
    if (!result.hint && !result.go && !counter.count && !counter.after) { showHint(0); return; }
    idleTimer = setTimeout(resetCount, IDLE_RESET);
    if (result.go) {
      ignoreUntil = now + SWITCH_COOLDOWN;
      show(state.index + result.go, result.go > 0 ? "top" : "bottom");
      return;
    }
    showHint(result.hint);
  }, { passive: true });
  const observer = new ResizeObserver(scheduleFades);
  observer.observe(scroll);
  dialog.querySelector("#changelog-close").addEventListener("click", close);
  dialog.addEventListener("click", event => { if (event.target === dialog) close(); });
  dialog.querySelector("#changelog-close").focus({ preventScroll: true });
  const trapFocus = event => {
    if (event.key !== "Tab") return;
    const button = dialog.querySelector("#changelog-close");
    event.preventDefault();
    (document.activeElement === button ? scroll : button).focus({ preventScroll: true });
  };
  dialog.addEventListener("keydown", trapFocus);
  return () => { observer.disconnect(); cancelAnimationFrame(frame); clearTimeout(idleTimer); };
}

export function parseYamlLite(text) {
  const lines = [];
  for (const raw of text.replace(/^\uFEFF/, "").split(/\r?\n/)) {
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    lines.push({ indent: raw.match(/^ */)[0].length, text: trimmed });
  }
  let pos = 0;
  const isItem = line => line.text === "-" || line.text.startsWith("- ");
  const keyOf = text => text.match(/^([A-Za-z_][\w-]*):(?:\s+(.*))?$/);
  const scalar = value => {
    const text = value.trim();
    if (text.startsWith('"')) {
      const end = text.lastIndexOf('"');
      const body = end > 0 ? text.slice(0, end + 1) : text;
      try { return JSON.parse(body); } catch { return body.slice(1, -1); }
    }
    if (text.startsWith("'")) {
      const end = text.lastIndexOf("'");
      return (end > 0 ? text.slice(1, end) : text.slice(1)).replace(/''/g, "'");
    }
    const bare = text.replace(/\s+#.*$/, "");
    if (bare === "true") return true;
    if (bare === "false") return false;
    if (bare === "null" || bare === "~" || bare === "") return null;
    return bare;
  };
  function parseBlock() {
    if (pos >= lines.length) return null;
    return isItem(lines[pos]) ? parseList(lines[pos].indent) : parseMap(lines[pos].indent);
  }
  function parseMap(indent) {
    const out = {};
    while (pos < lines.length && lines[pos].indent === indent && !isItem(lines[pos])) {
      const match = keyOf(lines[pos].text);
      pos++;
      if (!match) continue;
      const [, key, rest] = match;
      if (rest === undefined || rest === "") {
        const next = lines[pos];
        out[key] = next && (next.indent > indent || (next.indent === indent && isItem(next))) ? parseBlock() : null;
      } else out[key] = scalar(rest);
    }
    return out;
  }
  function parseList(indent) {
    const out = [];
    while (pos < lines.length && lines[pos].indent === indent && isItem(lines[pos])) {
      const line = lines[pos];
      const content = line.text.slice(1).trim();
      pos++;
      if (!content) { out.push(pos < lines.length && lines[pos].indent > indent ? parseBlock() : null); continue; }
      if (keyOf(content)) {
        const keyIndent = indent + (line.text.length - content.length);
        pos--;
        lines[pos] = { indent: keyIndent, text: content };
        out.push(parseMap(keyIndent));
      } else out.push(scalar(content));
    }
    return out;
  }
  return parseBlock();
}
