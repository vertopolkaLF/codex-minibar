import assert from "node:assert/strict";
import test from "node:test";

const { didLimitsReset } = await import(process.env.MINIBAR_RESET_TEST_MODULE);
const { normalizeSettings, watchedMetrics } = await import(process.env.MINIBAR_RENDER_TEST_MODULE);

const GEMINI = "antigravity.gemini";
const THIRD_PARTY = "antigravity.thirdParty";
const GEMINI_WEEKLY = "antigravity.geminiWeekly";
const THIRD_PARTY_WEEKLY = "antigravity.thirdPartyWeekly";
const BEFORE = "2026-12-08T11:50:00Z";
const DEADLINE = "2026-12-08T12:00:00Z";
const AFTER = "2026-12-08T12:03:00Z";
const NEXT_SESSION = "2026-12-08T17:03:00Z";
const NEXT_WEEK = "2026-12-15T12:00:00Z";

function metric(id, used, reset, duration = id.endsWith("Weekly") ? 10_080 : 300) {
  return { id, label: id, window: { used_percent: used, remaining_percent: 100 - used, resets_at: reset, duration_minutes: duration } };
}

function observation(sampledAt, metrics, watchedIds = metrics.map(item => item.id), kind = "antigravity", id = "work") {
  const provider = { id, kind, sampled_at: sampledAt, metrics };
  const settings = normalizeSettings({
    provider: id,
    widget: watchedIds.length === 1 ? "single_limit" : "dual_limit",
    singleMetricId: watchedIds[0],
    metricIds: watchedIds,
  });
  return { provider, metrics: watchedMetrics(provider, settings) };
}

test("Antigravity idle deadlines can keep sliding without ever triggering a reset", () => {
  const first = observation(BEFORE, [metric(GEMINI, 0, "2026-12-08T16:50:00Z")]);
  const second = observation(AFTER, [metric(GEMINI, 0, NEXT_SESSION)]);
  const afterSleep = observation("2026-12-09T09:00:00Z", [metric(GEMINI, 0, "2026-12-09T14:00:00Z")]);
  assert.equal(didLimitsReset(first, second), false);
  assert.equal(didLimitsReset(second, afterSleep), false);
});

test("Antigravity ignores a balance jump recorded before the previous deadline", () => {
  for (const id of [GEMINI, THIRD_PARTY_WEEKLY]) {
    const before = observation(BEFORE, [metric(id, 80, DEADLINE)]);
    const early = observation("2026-12-08T11:55:00Z", [metric(id, 0, NEXT_SESSION)]);
    const cached = observation(BEFORE, [metric(id, 0, NEXT_SESSION)]);
    assert.equal(didLimitsReset(before, early), false);
    assert.equal(didLimitsReset(before, cached), false);
  }
});

test("Antigravity animates refilled sessions and weekly quotas once after expiry", () => {
  for (const [id, nextDeadline] of [[GEMINI, NEXT_SESSION], [THIRD_PARTY, null], [GEMINI_WEEKLY, NEXT_WEEK]]) {
    const before = observation(BEFORE, [metric(id, 5, DEADLINE)]);
    const replenished = observation(AFTER, [metric(id, 0, nextDeadline)]);
    assert.equal(didLimitsReset(before, replenished), true);
    assert.equal(didLimitsReset(replenished, replenished), false);
  }
});

test("Antigravity requires a full refill and a valid deadline for weekly resets", () => {
  const before = observation(BEFORE, [metric(THIRD_PARTY_WEEKLY, 80, DEADLINE)]);
  for (const next of [metric(THIRD_PARTY_WEEKLY, 20, NEXT_WEEK), metric(THIRD_PARTY_WEEKLY, 0, null), metric(THIRD_PARTY_WEEKLY, 0, DEADLINE)]) {
    assert.equal(didLimitsReset(before, observation(AFTER, [next])), false);
  }
});

test("each Antigravity session checks its own weekly quota even on a single-session key", () => {
  for (const [session, weekly, otherWeekly] of [
    [GEMINI, GEMINI_WEEKLY, THIRD_PARTY_WEEKLY],
    [THIRD_PARTY, THIRD_PARTY_WEEKLY, GEMINI_WEEKLY],
  ]) {
    const before = observation(BEFORE, [metric(session, 100, DEADLINE)], [session]);
    const refilled = metric(session, 0, NEXT_SESSION);
    const blocked = observation(AFTER, [refilled, metric(weekly, 100, NEXT_WEEK)], [session]);
    const unblocked = observation(AFTER, [refilled, metric(otherWeekly, 100, NEXT_WEEK)], [session]);
    assert.equal(didLimitsReset(before, blocked), false);
    assert.equal(didLimitsReset(before, unblocked), true);
  }
});

test("an unavailable row or a different account cannot masquerade as a reset", () => {
  const ids = [GEMINI, THIRD_PARTY];
  const before = observation(BEFORE, [metric(GEMINI, 90, DEADLINE), metric(THIRD_PARTY, 0, NEXT_SESSION)], ids);
  const missing = observation(AFTER, [metric(THIRD_PARTY, 0, NEXT_SESSION)], ids);
  const otherAccount = observation(AFTER, [metric(GEMINI, 0, NEXT_SESSION)], ids, "antigravity", "personal");
  assert.equal(didLimitsReset(before, missing), false);
  assert.equal(didLimitsReset(before, otherAccount), false);
});

test("Codex still detects an early reset by a large balance increase", () => {
  const id = "codex.session";
  const before = observation(BEFORE, [metric(id, 70, NEXT_SESSION)], [id], "codex");
  const replenished = observation(AFTER, [metric(id, 0, NEXT_SESSION)], [id], "codex");
  assert.equal(didLimitsReset(before, replenished), true);
});

function groupMetric(id, remainingTotal, capacity, reset, duration = null) {
  const usedTotal = capacity - remainingTotal;
  const used = Math.floor((usedTotal * 100) / capacity);
  return {
    id,
    label: id,
    window: {
      used_percent: used,
      remaining_percent: 100 - used,
      resets_at: reset,
      duration_minutes: duration,
      used_total: usedTotal,
      remaining_total: remainingTotal,
      capacity,
    },
  };
}

test("Antigravity group reset triggers only when remaining_total rises after an expired reset", () => {
  const before = observation(BEFORE, [groupMetric(GEMINI, 120, 200, DEADLINE)], [GEMINI], "antigravity", "group:antigravity");
  const refilled = observation(AFTER, [groupMetric(GEMINI, 200, 200, null)], [GEMINI], "antigravity", "group:antigravity");
  const partialNext = observation(AFTER, [groupMetric(GEMINI, 180, 200, NEXT_SESSION)], [GEMINI], "antigravity", "group:antigravity");
  const early = observation("2026-12-08T11:55:00Z", [groupMetric(GEMINI, 200, 200, NEXT_SESSION)], [GEMINI], "antigravity", "group:antigravity");
  const idle = observation(AFTER, [groupMetric(GEMINI, 120, 200, NEXT_SESSION)], [GEMINI], "antigravity", "group:antigravity");
  assert.equal(didLimitsReset(before, refilled), true);
  assert.equal(didLimitsReset(before, partialNext), true);
  assert.equal(didLimitsReset(before, early), false);
  assert.equal(didLimitsReset(before, idle), false);
});

test("capacity changes never trigger a group reset burst", () => {
  const before = observation(BEFORE, [groupMetric(GEMINI, 100, 200, DEADLINE)], [GEMINI], "antigravity", "group:antigravity");
  const addedMember = observation(AFTER, [groupMetric(GEMINI, 200, 300, NEXT_SESSION)], [GEMINI], "antigravity", "group:antigravity");
  assert.equal(didLimitsReset(before, addedMember), false);

  const codexBefore = observation(BEFORE, [groupMetric("codex.session", 100, 200, DEADLINE)], ["codex.session"], "codex", "group:codex");
  const codexAdded = observation(AFTER, [groupMetric("codex.session", 200, 300, NEXT_SESSION)], ["codex.session"], "codex", "group:codex");
  assert.equal(didLimitsReset(codexBefore, codexAdded), false);
});

test("non-Antigravity group reset triggers when a single member refills in a large group", () => {
  const id = "codex.session";
  const before = observation(BEFORE, [groupMetric(id, 200, 400, DEADLINE)], [id], "codex", "group:codex");
  // +100 remaining_total is only +25% normalized, so it relies on remaining_total >= 35.
  const oneAccountReset = observation(AFTER, [groupMetric(id, 300, 400, NEXT_SESSION)], [id], "codex", "group:codex");
  assert.equal(didLimitsReset(before, oneAccountReset), true);
});
