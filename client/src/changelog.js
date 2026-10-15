const escapeHtml = value => String(value).replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

export const versionKey = value => String(value ?? "").replace(/^v\s*/i, "").split(".").map(part => Number(part) || 0).join(".").replace(/(\.0)+$/, "");
export const changelogFlag = entry => Object.entries(entry).some(([key, value]) => key.toLowerCase() === "showafterlaunch" && value === true);

export function launchChangelogEntries(entries, version) {
  return entries.filter(entry => entry.version && versionKey(entry.version) === versionKey(version) && changelogFlag(entry));
}

export function changelogWindow(center, count) {
  return { start: Math.max(0, center - 3), end: Math.min(count, center + 4) };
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
  return `<div class="modal-backdrop" id="changelog-dialog"><section class="modal-card changelog" role="dialog" aria-modal="true" aria-label="패치노트"><button class="cl-close" id="changelog-close" aria-label="패치노트 닫기"><svg viewBox="0 0 36 36" aria-hidden="true"><path d="M12 12 24 24M24 12 12 24"/></svg></button><section class="cl-scroll-wrap"><div class="cl-scroll" id="changelog-scroll" tabindex="0" aria-label="버전별 패치노트"><div class="cl-spacer cl-before" aria-hidden="true"></div><div class="cl-releases"></div><div class="cl-spacer cl-after" aria-hidden="true"></div></div><i class="cl-fade cl-fade-top" aria-hidden="true"></i><i class="cl-fade cl-fade-bottom" aria-hidden="true"></i></section></section></div>`;
}

// Only the current release and up to three neighbours in either direction live in the DOM.
// Measured spacer heights and an article anchor keep the viewport steady as the window moves.
export function bindChangelogDialog(state, close) {
  const dialog = document.querySelector("#changelog-dialog");
  const scroll = dialog.querySelector("#changelog-scroll");
  const wrap = dialog.querySelector(".cl-scroll-wrap");
  const releases = dialog.querySelector(".cl-releases");
  const before = dialog.querySelector(".cl-before");
  const after = dialog.querySelector(".cl-after");
  const heights = state.heights ||= state.entries.map(() => 320);
  let range;
  let frame = 0;
  const sum = (start, end) => heights.slice(start, end).reduce((total, height) => total + height, 0);
  const articles = () => [...releases.children];
  const measure = () => {
    const lastIndex = state.entries.length - 1;
    for (const article of articles()) {
      const index = Number(article.dataset.index);
      // Let even a short final release reach the top and fully push out the previous title.
      if (lastIndex > 0 && index === lastIndex) article.style.minHeight = `${scroll.clientHeight}px`;
      heights[index] = article.offsetHeight;
    }
    before.style.height = `${sum(0, range.start)}px`;
    after.style.height = `${sum(range.end, heights.length)}px`;
  };
  const draw = center => {
    const next = changelogWindow(center, state.entries.length);
    if (range && next.start === range.start && next.end === range.end) return;
    const anchor = articles().find(article => Number(article.dataset.index) === center);
    const offset = anchor ? anchor.getBoundingClientRect().top - scroll.getBoundingClientRect().top : sum(0, center) - scroll.scrollTop;
    range = next;
    releases.innerHTML = state.entries.slice(range.start, range.end).map((entry, index) => changelogArticle(entry, range.start + index)).join("");
    measure();
    const replacement = articles().find(article => Number(article.dataset.index) === center);
    if (replacement) scroll.scrollTop += replacement.getBoundingClientRect().top - scroll.getBoundingClientRect().top - offset;
  };
  const update = () => {
    frame = 0;
    const bounds = scroll.getBoundingClientRect();
    const current = articles().find(article => article.getBoundingClientRect().bottom > bounds.top + 1 && article.getBoundingClientRect().top <= bounds.top + 1);
    let center = current ? Number(current.dataset.index) : 0;
    if (!current) {
      let bottom = heights[0] || 0;
      while (center < heights.length - 1 && bottom <= scroll.scrollTop) bottom += heights[++center];
    }
    if (!state.entries.length) return;
    state.center = center;
    draw(state.center);
    const article = articles().find(candidate => Number(candidate.dataset.index) === state.center);
    const head = article.querySelector(".cl-head");
    const headBounds = head?.getBoundingClientRect();
    const incoming = article.nextElementSibling?.querySelector(".cl-head")?.getBoundingClientRect();
    const headBottom = headBounds ? Math.max(0, headBounds.bottom - bounds.top) : 0;
    const pushing = !!headBounds && headBounds.top < bounds.top - .5;
    const titleNear = !!incoming && incoming.top < bounds.top + headBottom + 34;
    wrap.style.setProperty("--cl-head-bottom", `${headBottom}px`);
    wrap.classList.toggle("cl-top-overflow", scroll.scrollTop > 1 && !pushing && !titleNear);
    wrap.classList.toggle("cl-bottom-overflow", scroll.scrollTop < scroll.scrollHeight - scroll.clientHeight - 1 && !pushing);
    state.scrollTop = scroll.scrollTop;
  };
  const schedule = () => { if (!frame) frame = requestAnimationFrame(update); };
  draw(state.center || 0);
  scroll.scrollTop = state.scrollTop || 0;
  update();
  scroll.addEventListener("scroll", schedule, { passive: true });
  const observer = new ResizeObserver(() => {
    const anchor = articles().find(article => Number(article.dataset.index) === state.center);
    const offset = anchor?.getBoundingClientRect().top;
    measure();
    if (anchor && offset !== undefined) scroll.scrollTop += anchor.getBoundingClientRect().top - offset;
    schedule();
  });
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
  return () => { observer.disconnect(); cancelAnimationFrame(frame); };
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
