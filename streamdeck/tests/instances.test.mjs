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
