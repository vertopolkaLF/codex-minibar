import assert from "node:assert/strict";
import test from "node:test";

const { normalizeSettings, needsMigration, selectedProvider, renderIndicator } = await import(process.env.MINIBAR_RENDER_TEST_MODULE);
const window = used => ({ used_percent: used, remaining_percent: 100 - used, resets_at: null, duration_minutes: 300 });
const instance = (kind, id, used, badge = null) => ({
  id, kind, source_id: id, name: kind, badge, badge_rgb: badge ? [10, 200, 90] : null,
  account_name: "Same name", icon: kind, brand_rgb: [200, 100, 50],
  primary: window(used), secondary: window(used), additional: [],
  metrics: [{ id: `${kind}.session`, label: "5h", window: window(used) }],
});
const snapshot = {
  providers: [
    instance("claude", "claude-19a2b-1", 80, "WO"),
    instance("claude", "claude", 7, "CL"),
    instance("codex", "codex", 7),
    instance("codex", "work", 40),
  ],
};

test("keys select the primary instance by its driver id", () => {
  const settings = normalizeSettings({ provider: "claude" });
  assert.equal(selectedProvider(snapshot, settings).primary.remaining_percent, 93);
});

test("two keys for the same driver render their independently selected instances", () => {
  const settings = normalizeSettings({ provider: "claude", singleMetricId: "claude.session", presentation: "numbers", resetDisplay: "hidden", font: "segoe" });
  const work = { ...settings, provider: "claude-19a2b-1" };
  const firstSvg = decodeURIComponent(renderIndicator(snapshot, settings, true));
  const secondSvg = decodeURIComponent(renderIndicator(snapshot, work, true));
  assert.match(firstSvg, /93%/);
  assert.match(secondSvg, /20%/);
  assert.notEqual(firstSvg, secondSvg);
});

test("removed instances never fall back to another instance", () => {
  assert.equal(selectedProvider(snapshot, normalizeSettings({ provider: "claude-gone-1" })), null);
  const onlyWork = { providers: [snapshot.providers[0]] };
  assert.equal(selectedProvider(onlyWork, normalizeSettings({ provider: "claude" })), null);
});

test("legacy account selections migrate to the matching instance id", () => {
  const legacy = { provider: "codex", profileIds: { codex: "work", claude: "default" } };
  assert.equal(needsMigration(legacy), true);
  const settings = normalizeSettings(legacy);
  assert.equal(settings.provider, "work");
  assert.equal("profileIds" in settings, false);
  assert.equal(needsMigration(settings), false);
  assert.equal(selectedProvider(snapshot, settings).primary.remaining_percent, 60);
  assert.equal(normalizeSettings({ provider: "claude", profileIds: { claude: "default" } }).provider, "claude");
});

test("provider cycling migrates each account and keeps instances distinct", () => {
  const settings = normalizeSettings({
    clickAction: "cycle_provider",
    cycleProviders: ["claude", "codex", "cursor"],
    profileIds: { claude: "claude-19a2b-1", codex: "default" },
  });
  assert.deepEqual(settings.cycleProviders, ["claude-19a2b-1", "codex", "cursor"]);
  assert.equal(selectedProvider(snapshot, settings).primary.remaining_percent, 20);
  assert.equal(selectedProvider(snapshot, { ...settings, cycleIndex: 1 }).primary.remaining_percent, 93);
});

test("logo watermark carries the instance badge", () => {
  const settings = normalizeSettings({ provider: "claude-19a2b-1", singleMetricId: "claude.session", presentation: "rings", providerMark: "logo" });
  assert.match(decodeURIComponent(renderIndicator(snapshot, settings, true)), />WO</);
  const solo = normalizeSettings({ provider: "codex", presentation: "rings", providerMark: "logo" });
  assert.doesNotMatch(decodeURIComponent(renderIndicator(snapshot, solo, true)), /font-size="20" font-weight="800"/);
});

const renderLogoSvg = (icon, kind = icon, badge = null) => {
  const customSnapshot = {
    providers: [{
      ...instance(kind, icon, 25, badge),
      icon,
      metrics: [{ id: `${icon}.session`, label: "5h", window: window(25) }],
    }],
  };
  const settings = normalizeSettings({
    provider: icon,
    singleMetricId: `${icon}.session`,
    presentation: "rings",
    providerMark: "logo",
  });
  return decodeURIComponent(renderIndicator(customSnapshot, settings, true));
};

test("every built-in provider icon renders its own logo instead of falling back to codex", () => {
  const expectedSnippets = {
    codex: "M8.086.457",
    chatgpt: "M22.282 9.821",
    claude: "m50.228 170.321",
    cursor: "M11.503.131",
    opencode: "M22 24H2V0h20z",
    openrouter: "M18.654 3.87",
    antigravity: "M85.2843 88.0301",
    grok: "M9.27 15.29",
    kiro: "M49.375 241.177",
    commandcode: "M38 38H27",
    workbuddy: "M7.2 8.4",
    freebuff: "M0 31.07",
    muse: "M63.043 0",
    copilot: "M79.7057 21.6044",
    zai: "M52.3767 10.0721",
    kimi: "M21.7202 0.939941",
    deepseek: "M27.501 8.46875",
    zed: "M2.25 1.5a.75.75",
    groq: "M12.036 2c-3.853",
  };

  for (const [icon, snippet] of Object.entries(expectedSnippets)) {
    const svg = renderLogoSvg(icon);
    assert.ok(svg.includes(snippet), `expected ${icon} SVG to include its own artwork`);
    if (icon !== "codex") {
      assert.ok(!svg.includes("M8.086.457"), `expected ${icon} not to fall back to codex logo`);
    }
  }
});

test("stroke-based provider logos render with stroke instead of solid fill", () => {
  const commandcode = renderLogoSvg("commandcode");
  assert.match(commandcode, /<path d="M38 38H27[^"]*" fill="none" stroke="#ffffff" stroke-opacity="0\.2" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"\/>/);

  const workbuddy = renderLogoSvg("workbuddy");
  assert.match(workbuddy, /<rect x="3\.2" y="3\.2" width="17\.6" height="17\.6" rx="5" fill="none" stroke="#ffffff" stroke-opacity="0\.2" stroke-width="1\.6"\/>/);
  assert.match(workbuddy, /<path d="M7\.2 8\.4[^"]*" fill="none" stroke="#ffffff" stroke-opacity="0\.2" stroke-width="1\.8" stroke-linecap="round" stroke-linejoin="round"\/>/);
});

test("non-square and offset-origin logos center inside the watermark box", () => {
  const parseTranslate = svg => {
    const match = svg.match(/<g transform="translate\(([^ ]+) ([^)]+)\) scale\(/);
    assert.ok(match, "expected <g transform=\"translate(...)\">");
    return { tx: Number(match[1]), ty: Number(match[2]) };
  };

  const kiro = parseTranslate(renderLogoSvg("kiro"));
  assert.ok(kiro.tx > 21.5, `expected tall kiro logo to shift right, got tx=${kiro.tx}`);
  assert.equal(kiro.ty, 21.5);

  const muse = parseTranslate(renderLogoSvg("muse"));
  assert.equal(muse.tx, 21.5);
  assert.ok(muse.ty > 21.5, `expected wide muse logo to shift down, got ty=${muse.ty}`);

  const freebuff = parseTranslate(renderLogoSvg("freebuff"));
  assert.equal(freebuff.tx, 21.5);
  assert.ok(freebuff.ty < 21.5, `expected offset-y freebuff logo to shift up, got ty=${freebuff.ty}`);
});

test("unknown provider icons omit the logo watermark rather than showing codex", () => {
  const svg = renderLogoSvg("unknown-provider", "unknown-provider", "UP");
  assert.ok(!svg.includes("M8.086.457"));
  assert.ok(!svg.includes("<g transform="));
  assert.match(svg, />UP</);
});

const groupSnapshot = {
  providers: [
    {
      id: "group:antigravity",
      kind: "antigravity",
      source_id: "group:antigravity",
      name: "Antigravity",
      badge: null,
      badge_rgb: null,
      icon: "antigravity",
      brand_rgb: [66, 133, 244],
      account_name: null,
      plan_type: null,
      primary: { used_percent: 23, remaining_percent: 77, resets_at: null, duration_minutes: null, used_total: 70, remaining_total: 230, capacity: 300 },
      secondary: { used_percent: 0, remaining_percent: 100, resets_at: null, duration_minutes: null, used_total: 0, remaining_total: 300, capacity: 300 },
      additional: [],
      metrics: [
        {
          id: "antigravity.gemini",
          label: "Gemini 5h",
          window: { used_percent: 23, remaining_percent: 77, resets_at: null, duration_minutes: null, used_total: 70, remaining_total: 230, capacity: 300 },
        },
        {
          id: "antigravity.thirdParty",
          label: "Claude + GPT 5h",
          window: { used_percent: 50, remaining_percent: 50, resets_at: null, duration_minutes: null, used_total: 600, remaining_total: 600, capacity: 1200 },
        },
      ],
    },
    {
      id: "group:antigravity:Work",
      kind: "antigravity",
      source_id: "group:antigravity:Work",
      name: "Antigravity · Work",
      badge: "WO",
      badge_rgb: null,
      icon: "antigravity",
      brand_rgb: [66, 133, 244],
      account_name: null,
      plan_type: null,
      primary: { used_percent: 0, remaining_percent: 100, resets_at: null, duration_minutes: null, used_total: 0, remaining_total: 1200, capacity: 1200 },
      secondary: { used_percent: 0, remaining_percent: 100, resets_at: null, duration_minutes: null, used_total: 0, remaining_total: 1200, capacity: 1200 },
      additional: [],
      metrics: [
        {
          id: "antigravity.gemini",
          label: "Gemini 5h",
          window: { used_percent: 0, remaining_percent: 100, resets_at: null, duration_minutes: null, used_total: 0, remaining_total: 1200, capacity: 1200 },
        },
      ],
    },
    instance("codex", "codex", 10),
  ],
};

test("group snapshots render summed totals while normalizing fills to capacity", () => {
  const base = { provider: "group:antigravity", singleMetricId: "antigravity.gemini", resetDisplay: "hidden" };

  const ring = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "rings" }), true));
  assert.match(ring, />230%</);
  // 230/300 = 76.67% fill (< 100%), so it must NOT render the solid 100% single-circle path.
  assert.match(ring, /stroke-dasharray=/);

  const usedRing = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "rings", valueMode: "used" }), true));
  assert.match(usedRing, />70%</);

  const bars = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "bars" }), true));
  assert.match(bars, /width="92"/);

  const horiz = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "progress_horizontal" }), true));
  assert.match(horiz, />230%</);
  assert.match(horiz, /width="110\.40"/);

  const vert = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "progress_vertical" }), true));
  assert.match(vert, />230%</);
  assert.match(vert, /height="110\.40"/);

  const rail = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({ ...base, presentation: "progress_rail" }), true));
  assert.match(rail, />230%</);
  assert.match(rail, /height="110\.40"/);
});

test("four-digit group sums fit inside numbers and rings", () => {
  const workRing = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({
    provider: "group:antigravity:Work",
    singleMetricId: "antigravity.gemini",
    presentation: "rings",
    providerMark: "logo",
  }), true));
  assert.match(workRing, />1200%</);
  assert.match(workRing, /font-size="26"/);
  assert.match(workRing, />WO</);

  const sharedRing = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({
    provider: "group:antigravity",
    singleMetricId: "antigravity.gemini",
    presentation: "rings",
    providerMark: "logo",
  }), true));
  assert.doesNotMatch(sharedRing, />WO</);

  const numbers = decodeURIComponent(renderIndicator(groupSnapshot, normalizeSettings({
    provider: "group:antigravity:Work",
    singleMetricId: "antigravity.gemini",
    presentation: "numbers",
    resetDisplay: "hidden",
  }), true));
  assert.match(numbers, />1200%</);
  assert.doesNotMatch(numbers, /font-size="72"/);
});

test("missing or disbanded groups stay unavailable and cycling supports group ids", () => {
  assert.equal(selectedProvider(groupSnapshot, normalizeSettings({ provider: "group:antigravity:Gone" })), null);

  const cycling = normalizeSettings({
    clickAction: "cycle_provider",
    cycleProviders: ["group:antigravity", "codex"],
    cycleIndex: 0,
  });
  assert.equal(selectedProvider(groupSnapshot, cycling).id, "group:antigravity");
  assert.equal(selectedProvider(groupSnapshot, { ...cycling, cycleIndex: 1 }).id, "codex");
});

test("empty settings use rings and cycling across drivers finds the new limits (EXT-03, EXT-09)", () => {
  const empty = normalizeSettings({});
  assert.equal(empty.presentation, "rings");

  const settings = normalizeSettings({ clickAction: "cycle_provider", cycleIndex: 1 });
  assert.equal(settings.presentation, "rings");
  assert.match(decodeURIComponent(renderIndicator(snapshot, settings, true)), />93%</);

  // Suffix mapping preserves weekly when cycling from codex to claude.
  const multi = {
    providers: [{
      ...instance("claude", "claude", 10),
      metrics: [
        { id: "claude.session", label: "5h", window: window(10) },
        { id: "claude.weekly", label: "Weekly", window: window(65) },
      ],
    }],
  };
  const weeklyCycle = normalizeSettings({
    provider: "codex",
    singleMetricId: "codex.weekly",
    clickAction: "cycle_provider",
    cycleProviders: ["codex", "claude"],
    cycleIndex: 1,
    presentation: "numbers",
    resetDisplay: "hidden",
  });
  assert.match(decodeURIComponent(renderIndicator(multi, weeklyCycle, true)), />35%</);
});

test("zero usage does not draw a depleted ring in single or dual mode (EXT-11)", () => {
  const fresh = {
    providers: [{
      ...instance("codex", "codex", 0),
      metrics: [
        { id: "codex.session", label: "5h", window: window(0) },
        { id: "codex.weekly", label: "Weekly", window: window(0) },
      ],
    }],
  };
  const usedSingle = normalizeSettings({ valueMode: "used", presentation: "rings" });
  assert.doesNotMatch(decodeURIComponent(renderIndicator(fresh, usedSingle, true)), /#e64a48/);

  const usedDual = normalizeSettings({
    widget: "dual_limit",
    metricIds: ["codex.session", "codex.weekly"],
    valueMode: "used",
    presentation: "rings",
  });
  assert.doesNotMatch(decodeURIComponent(renderIndicator(fresh, usedDual, true)), /#e64a48/);
});

test("stacked numbers and bars respect resetDisplay time and hidden (EXT-10)", () => {
  const future = new Date(Date.now() + 90 * 60_000).toISOString();
  const clock = new Date(future).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", hour12: false });
  const timed = {
    providers: [{
      ...instance("codex", "codex", 20),
      metrics: [{ id: "codex.session", label: "5h", window: { used_percent: 20, remaining_percent: 80, resets_at: future, duration_minutes: 300 } }],
    }],
  };

  for (const presentation of ["numbers", "bars"]) {
    const timeSvg = decodeURIComponent(renderIndicator(timed, normalizeSettings({ presentation, resetDisplay: "time", showCountdown: true }), true));
    assert.ok(timeSvg.includes(`>${clock}<`), `${presentation} should render clock time ${clock}`);

    const hiddenSvg = decodeURIComponent(renderIndicator(timed, normalizeSettings({ presentation, resetDisplay: "hidden", showCountdown: true }), true));
    assert.doesNotMatch(hiddenSvg, /font-size="12"/, `${presentation} should hide reset footer when resetDisplay=hidden`);
  }
});

test("sub-minute remaining resets stay active and nearestReset skips expired windows (EXT-12, EXT-13)", () => {
  const soon = new Date(Date.now() + 30_000).toISOString();
  const expired = new Date(Date.now() - 30_000).toISOString();
  const later = new Date(Date.now() + 2 * 3600_000 + 30_000).toISOString();
  const soonClock = new Date(soon).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", hour12: false });

  const subMinuteSnapshot = {
    providers: [{
      ...instance("codex", "codex", 25),
      metrics: [{ id: "codex.session", label: "5h", window: { used_percent: 25, remaining_percent: 75, resets_at: soon, duration_minutes: 300 } }],
    }],
  };
  const countdownSvg = decodeURIComponent(renderIndicator(subMinuteSnapshot, normalizeSettings({ presentation: "reset_countdown" }), true));
  assert.match(countdownSvg, />0:01</);
  const ringTimeSvg = decodeURIComponent(renderIndicator(subMinuteSnapshot, normalizeSettings({ presentation: "rings", resetDisplay: "time" }), true));
  assert.ok(ringTimeSvg.includes(`>${soonClock}<`), `expected clock time ${soonClock} for sub-minute reset`);

  const dualSnapshot = {
    providers: [{
      ...instance("codex", "codex", 25),
      metrics: [
        { id: "codex.session", label: "5h", window: { used_percent: 25, remaining_percent: 75, resets_at: expired, duration_minutes: 300 } },
        { id: "codex.weekly", label: "Weekly", window: { used_percent: 50, remaining_percent: 50, resets_at: later, duration_minutes: 10_080 } },
      ],
    }],
  };
  const dualNumbers = decodeURIComponent(renderIndicator(dualSnapshot, normalizeSettings({
    widget: "dual_limit",
    metricIds: ["codex.session", "codex.weekly"],
    presentation: "numbers",
    resetDisplay: "countdown",
  }), true));
  assert.match(dualNumbers, />2:01</);
});
