// 서버가 자리를 맡아 두는 시간(server/src/main.rs의 LEAVE_GRACE, OFFLINE_GRACE)과 같아야 한다.
export const LEFT_GRACE_MS = 5 * 60 * 1000;
export const OFFLINE_GRACE_MS = 15 * 60 * 1000;

function scope(settings) {
  const address = settings.serverUrl.trim();
  const owner = settings.isGuest ? "guest" : settings.username || "";
  try {
    const url = new URL(address.includes("://") ? address : `${/^(localhost|127\.0\.0\.1|\[::1\])/.test(address) ? "http" : "https"}://${address}`);
    return { server: url.href.replace(/\/+$/, ""), owner };
  } catch { return { server: address, owner }; }
}

export function returnSeats(settings, now = Date.now()) {
  const current = scope(settings);
  settings.seatReturns = (settings.seatReturns || []).filter(seat =>
    seat && typeof seat.key === "string" && seat.key && /^[A-Z2-9]{6}$/.test(seat.code) &&
    Number.isFinite(seat.expiresAt) && seat.expiresAt > now);
  return settings.seatReturns.filter(seat => seat.server === current.server && seat.owner === current.owner);
}

export function rememberSeat(settings, code, key, isPublic, left = true, now = Date.now()) {
  if (!code || !key) return;
  const current = scope(settings);
  returnSeats(settings, now);
  settings.seatReturns = settings.seatReturns.filter(seat => !(seat.server === current.server && seat.owner === current.owner && seat.code === code));
  settings.seatReturns.push({ ...current, code, key, public: !!isPublic, leftAt: now, expiresAt: now + (left ? LEFT_GRACE_MS : OFFLINE_GRACE_MS) });
}

export function findReturnSeat(settings, code, now = Date.now()) {
  const seats = returnSeats(settings, now);
  return code ? seats.find(seat => seat.code === code) : seats.filter(seat => seat.public).sort((a, b) => b.leftAt - a.leftAt)[0];
}

export function forgetSeat(settings, code) {
  const current = scope(settings);
  settings.seatReturns = (settings.seatReturns || []).filter(seat => !(seat.server === current.server && seat.owner === current.owner && seat.code === code));
}

// 홈 화면의 "이전에 참가했던 구름으로 돌아가기"에 쓰는 가장 최근의 자리. 공개 여부와 관계없이 고른다.
export function latestReturnSeat(settings, now = Date.now()) {
  return returnSeats(settings, now).sort((a, b) => b.leftAt - a.leftAt)[0];
}
