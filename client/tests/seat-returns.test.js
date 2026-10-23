import test from "node:test";
import assert from "node:assert/strict";
import { LEFT_GRACE_MS, OFFLINE_GRACE_MS, rememberSeat, findReturnSeat, forgetSeat, returnSeats } from "../src/seat-returns.js";

const preferences = () => ({ serverUrl: "http://127.0.0.1:8080/", isGuest: true, username: null, seatReturns: [] });

test("return keys survive visits to other rooms and restart serialization", () => {
  const settings = preferences();
  rememberSeat(settings, "ABCDEF", "key-a", false, true, 1000);
  rememberSeat(settings, "GHJKLM", "key-b", true, true, 2000);
  const restored = JSON.parse(JSON.stringify(settings));
  assert.equal(findReturnSeat(restored, "ABCDEF", 3000).key, "key-a");
  assert.equal(findReturnSeat(restored, "GHJKLM", 3000).key, "key-b");
  assert.equal(findReturnSeat(restored, undefined, 3000).code, "GHJKLM");
});

test("explicit leave and connection loss use the server's different grace periods", () => {
  const settings = preferences();
  rememberSeat(settings, "ABCDEF", "left", true, true, 1000);
  rememberSeat(settings, "GHJKLM", "offline", true, false, 1000);
  assert.equal(findReturnSeat(settings, "ABCDEF", 1000 + LEFT_GRACE_MS - 1).key, "left");
  assert.equal(findReturnSeat(settings, "GHJKLM", 1000 + OFFLINE_GRACE_MS - 1).key, "offline");
  assert.equal(findReturnSeat(settings, "ABCDEF", 1000 + LEFT_GRACE_MS), undefined);
  assert.equal(findReturnSeat(settings, "GHJKLM", 1000 + LEFT_GRACE_MS).key, "offline");
  assert.equal(findReturnSeat(settings, "GHJKLM", 1000 + OFFLINE_GRACE_MS), undefined);
});

test("keys are scoped by server and account, and normalize localhost addresses", () => {
  const settings = preferences();
  settings.serverUrl = "localhost:8080";
  rememberSeat(settings, "ABCDEF", "guest", true, true, 1000);
  settings.serverUrl = "http://localhost:8080/";
  assert.equal(findReturnSeat(settings, "ABCDEF", 2000).key, "guest");
  settings.serverUrl = "http://localhost:8081/";
  assert.equal(findReturnSeat(settings, "ABCDEF", 2000), undefined);
  settings.serverUrl = "http://localhost:8080/";
  settings.isGuest = false; settings.username = "alice";
  assert.equal(findReturnSeat(settings, "ABCDEF", 2000), undefined);
});

test("public search selects the latest public return without selecting private rooms", () => {
  const settings = preferences();
  rememberSeat(settings, "ABCDEF", "older", true, true, 1000);
  rememberSeat(settings, "GHJKLM", "newer", true, true, 2000);
  rememberSeat(settings, "NPQRST", "private", false, true, 3000);
  assert.equal(findReturnSeat(settings, undefined, 4000).key, "newer");
  forgetSeat(settings, "GHJKLM");
  assert.equal(findReturnSeat(settings, undefined, 4000).key, "older");
});

test("renewed keys replace obsolete keys without duplicating room records", () => {
  const settings = preferences();
  rememberSeat(settings, "ABCDEF", "first", true, true, 1000);
  rememberSeat(settings, "ABCDEF", "renewed", true, true, 2000);
  assert.equal(returnSeats(settings, 3000).length, 1);
  assert.equal(findReturnSeat(settings, "ABCDEF", 3000).key, "renewed");
});
