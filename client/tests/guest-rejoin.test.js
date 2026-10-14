import test from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import net from "node:net";
import { spawn } from "node:child_process";
import { readFileSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { LEFT_GRACE_MS, rememberSeat, findReturnSeat, latestReturnSeat, forgetSeat } from "../src/seat-returns.js";

const executable = fileURLToPath(new URL(`../../target/debug/cloudroom-server${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));
const source = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");
const section = (start, end) => source.slice(source.indexOf(start), source.indexOf(end, source.indexOf(start)));
const flow = section("async function connectSession()", "function syncSeats()") +
  section("function handleSessionClosed(reason)", "function receiveSoundEvents(data)") +
  section("function dispatchSessionEvent(type, payload)", "function bindSettings()");
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
async function until(predicate, label = "Timed out") {
  const deadline = Date.now() + 5000;
  while (!predicate()) { if (Date.now() > deadline) throw new Error(label); await pause(10); }
}

function client(serverUrl, saved) {
  const noop = () => {};
  const errors = [];
  const context = vm.createContext({
    settings: saved || { serverUrl, isGuest: true, username: null, resumeCode: null, resumeKey: null, leftAt: null, seatReturns: [] },
    LEFT_GRACE_MS, rememberSeat, findReturnSeat, forgetSeat,
    sessionAttemptId: 0, sessionDisconnect: Promise.resolve(), sessionFallback: null, pendingSessionEvents: [],
    sessionConnected: false, sessionJoined: false, sessionAttempting: false, sessionIntent: "create",
    sessionMembers: [], roomCode: "", roomPublic: false, roomChat: false, roomHost: -1, roomAckTimer: null,
    sessionMuted: new Set(), seatBySlot: new Map(), view: "home", mySlot: -1,
    profileData: null, sleeping: false, profileTimer: null, optionsOpen: false, leaveDialogOpen: false, chatLog: [], chatDraft: "", chatDialogOpen: false,
    Date, Promise, console: { error: (...args) => errors.push(args.map(String).join(" ")) }, clearTimeout, setTimeout,
    persist: async () => {}, displayName: () => "Test guest", effectiveEmoji: () => "1f4a7",
    serverReachable: async () => true,
    diagnosticLog: noop, notify: noop, resetChatCooldown: noop, render: noop, syncSeats: noop,
    stashChat: noop, restoreChat: noop, playNotification: noop, clearSpeaking: noop, closeMemberMenu: noop,
    logMemberChanges: noop, announceEntries: noop, updateSessionView: () => true, receiveSoundEvents: noop,
    showOffline: noop, showToast: noop, scheduleChatLock: noop,
    offline: false, reconnecting: false, publicDialogOpen: false, chatLockAt: 0, chatLockTimer: null, persistTimer: null,
  });
  context.clearOffline = () => { context.offline = false; context.reconnecting = false; };
  let active;
  const peers = [];
  const calls = [];
  context.invoke = async (command, args = {}) => {
    calls.push({ command, ...args });
    if (command === "disconnect_session") {
      const peer = active; active = null;
      if (peer?.socket.readyState === WebSocket.OPEN) {
        if (args.leave) peer.socket.send(JSON.stringify({ t: "leave" }));
        peer.socket.close();
        await until(() => peer.socket.readyState === WebSocket.CLOSED);
      }
      return;
    }
    assert.equal(command, "connect_session");
    const socket = new WebSocket(`${serverUrl.replace("http:", "ws:")}ws?nick=TestGuest`, "cloudroom-v1");
    const queue = [];
    const peer = { socket, initial: true };
    peers.push(peer); active = peer;
    socket.addEventListener("message", event => {
      if (peer.initial) queue.push(event.data);
      else context.dispatchSessionEvent("message", { connectionId: args.connectionId, text: event.data });
    });
    socket.addEventListener("close", () => context.dispatchSessionEvent("closed", { connectionId: args.connectionId, reason: "closed" }));
    await until(() => socket.readyState === WebSocket.OPEN, "WebSocket did not open");
    socket.send(JSON.stringify({ t: "sounds", key: "plastic", mouse: "plastic", pen: "paper", emoji: "1f4a7" }));
    socket.send(JSON.stringify(args.resumeKey ? { t: "resume", code: args.code, key: args.resumeKey, ticket: args.ticket } :
      args.random ? { t: "join_random" } : args.create ? { t: "create", public: args.public, chat: args.chat } : { t: "join", code: args.code }));
    await until(() => queue.some(text => ["resume", "error"].includes(JSON.parse(text).t)), "No joined/resume response");
    peer.initial = false;
    return queue;
  };
  vm.runInContext(flow, context);
  return {
    context, calls,
    async enter(intent, code = "") {
      context.sessionIntent = intent; context.roomCode = code;
      await context.connectSession();
      await until(() => !context.sessionAttempting);
      if (errors.length) throw new Error(errors.pop());
    },
    async leave() { context.leaveSession(true); await context.sessionDisconnect; },
    async publish() { active.socket.send(JSON.stringify({ t: "visibility", public: true })); await until(() => context.roomPublic); },
    close() { for (const peer of peers) if (peer.socket.readyState < WebSocket.CLOSING) peer.socket.close(); },
  };
}

async function startServer(port, data) {
  const server = spawn(executable, [], { windowsHide: true, env: { ...process.env, PORT: String(port), CLOUDROOM_DATA: data, CLOUDROOM_TRUST_PROXY: "0" }, stdio: ["ignore", "ignore", "pipe"] });
  let ready = false;
  server.stderr.on("data", chunk => { if (chunk.toString().includes("listening")) ready = true; });
  await until(() => ready);
  return server;
}
async function stopServer(server) {
  server.kill();
  await until(() => server.exitCode !== null || server.signalCode !== null);
}

test("guest seat recovery against the unmodified local server", { skip: !existsSync(executable), timeout: 30000 }, async t => {
  const reservation = net.createServer();
  await new Promise(resolve => reservation.listen(0, "127.0.0.1", resolve));
  const port = reservation.address().port;
  await new Promise(resolve => reservation.close(resolve));
  const data = mkdtempSync(join(tmpdir(), "cloudroom-guest-test-"));
  let server = await startServer(port, data);
  const clients = [];
  t.after(async () => {
    for (const c of clients) c.close();
    await stopServer(server);
    rmSync(data, { recursive: true, force: true });
  });
  const url = `http://127.0.0.1:${port}/`;
  const guest = client(url); clients.push(guest);

  await t.test("direct return and A → B → A retain the same slot without offline duplicates", async () => {
    await guest.enter("create");
    const code = guest.context.roomCode;
    const slot = guest.context.mySlot;
    const originalKey = guest.context.settings.resumeKey;
    await guest.leave();
    await guest.enter("create");
    await guest.leave();
    await guest.enter("join", code);
    assert.equal(guest.context.mySlot, slot);
    assert.equal(guest.context.sessionMembers.length, 1);
    assert.equal(guest.context.sessionMembers.filter(m => m.offline).length, 0);
    assert.notEqual(guest.context.settings.resumeKey, originalKey);
    assert.equal(guest.calls.filter(call => call.command === "connect_session").at(-1).resumeKey, originalKey);
  });

  await t.test("returning from the home dialog resumes the previous seat; random join does not", async () => {
    await guest.publish();
    const code = guest.context.roomCode;
    const slot = guest.context.mySlot;
    await guest.leave();
    assert.equal(latestReturnSeat(guest.context.settings).code, code);
    await guest.enter("random");
    assert.equal(guest.calls.filter(call => call.command === "connect_session").at(-1).resumeKey, null);
    await guest.leave();
    await guest.enter("join", latestReturnSeat(guest.context.settings).code);
    assert.equal(guest.context.roomCode, code);
    assert.equal(guest.context.mySlot, slot);
    assert.equal(guest.context.sessionMembers.filter(m => !m.offline).length, 1);
  });

  await t.test("saved keys survive restart and stale connection events cannot remove the new seat", async () => {
    const code = guest.context.roomCode;
    await guest.leave();
    const restarted = client(url, JSON.parse(JSON.stringify(guest.context.settings))); clients.push(restarted);
    await restarted.enter("join", code);
    assert.equal(restarted.context.sessionMembers.length, 1);
    restarted.context.dispatchSessionEvent("message", { connectionId: 0, text: JSON.stringify({ t: "left" }) });
    restarted.context.dispatchSessionEvent("closed", { connectionId: 0, reason: "late old close" });
    assert.equal(restarted.context.sessionJoined, true);
    assert.ok(restarted.context.settings.resumeKey);
    await restarted.leave();
  });

  await t.test("not_found drops only the missing key and retries normal join once", async () => {
    const host = client(url); clients.push(host);
    await host.enter("create");
    const code = host.context.roomCode;
    rememberSeat(guest.context.settings, code, "missing-key", false);
    const before = guest.calls.length;
    await guest.enter("join", code);
    await until(() => guest.context.sessionJoined);
    const attempts = guest.calls.slice(before).filter(call => call.command === "connect_session");
    assert.equal(attempts.length, 2);
    assert.equal(attempts[0].resumeKey, "missing-key");
    assert.equal(attempts[1].resumeKey, null);
    assert.equal(guest.context.sessionMembers.length, 2);
    assert.equal(guest.context.sessionMembers.filter(m => m.offline).length, 0);
    await guest.leave();
  });

  await t.test("rapid re-entry waits for the previous disconnect", async () => {
    await guest.enter("create");
    const code = guest.context.roomCode;
    guest.context.leaveSession(true);
    await guest.enter("join", code);
    assert.equal(guest.context.sessionMembers.length, 1);
    assert.equal(guest.context.sessionMembers.filter(m => m.offline).length, 0);
  });

  await t.test("a network failure preserves the key for another return attempt", async () => {
    const code = guest.context.roomCode;
    await guest.leave();
    const key = findReturnSeat(guest.context.settings, code).key;
    const transport = guest.context.invoke;
    guest.context.invoke = async (command, args) => {
      if (command === "connect_session") throw new Error("temporary connection failure");
      return transport(command, args);
    };
    await assert.rejects(guest.enter("join", code), /temporary connection failure/);
    assert.equal(findReturnSeat(guest.context.settings, code).key, key);
    guest.context.invoke = transport;
    await guest.enter("join", code);
    assert.equal(guest.context.sessionMembers.length, 1);
  });

  await t.test("after a server restart, client tickets recreate the room with its settings and host", async () => {
    await guest.leave();
    const host = client(url); clients.push(host);
    const other = client(url); clients.push(other);
    host.context.settings.pinPublic = true; host.context.settings.pinChat = true;
    await host.enter("create");
    assert.equal(host.context.roomPublic, true);
    assert.equal(host.context.roomChat, true);
    assert.ok(host.context.chatLockAt > Date.now(), "chat can still be turned off right after creation");
    const code = host.context.roomCode;
    await other.enter("join", code);
    await until(() => host.context.settings.roomTicket && other.context.settings.roomTicket && host.context.sessionMembers.length === 2, "tickets were not issued");
    assert.ok(JSON.stringify({ t: "resume", code, key: other.context.settings.resumeKey, ticket: other.context.settings.roomTicket.token }).length < 1024);
    const hostSlot = host.context.mySlot;
    const usedTicket = other.context.settings.roomTicket.token;

    await stopServer(server);
    await until(() => host.context.reconnecting && other.context.reconnecting, "clients did not enter reconnect mode");
    assert.equal(host.context.view, "session");
    assert.equal(host.context.sessionMembers.length, 2, "members stay on screen while reconnecting");
    server = await startServer(port, data);

    // The non-host comes back first and holds the room until the original host returns.
    other.context.sessionIntent = "resume"; await other.context.connectSession();
    await until(() => other.context.sessionJoined, "non-host did not restore");
    assert.equal(other.context.reconnecting, false);
    assert.equal(other.context.roomCode, code);
    assert.equal(other.context.roomPublic, true);
    assert.equal(other.context.roomChat, true);
    host.context.sessionIntent = "resume"; await host.context.connectSession();
    await until(() => host.context.sessionJoined && host.context.sessionMembers.length === 2, "host did not restore");
    assert.equal(host.context.mySlot, hostSlot);
    assert.equal(host.context.roomHost, hostSlot);
    await until(() => other.context.roomHost === hostSlot);

    const thief = client(url); clients.push(thief);
    thief.context.settings.resumeCode = code; thief.context.settings.resumeKey = "stale"; thief.context.settings.roomTicket = { code, token: usedTicket };
    thief.context.sessionIntent = "resume"; await thief.context.connectSession();
    assert.equal(thief.context.sessionJoined, false, "a ticket cannot restore a seat twice");
  });
});
