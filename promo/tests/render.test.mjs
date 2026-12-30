import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const PROMO_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const RENDER_SH = path.join(PROMO_DIR, "render.sh");

function findBash() {
  if (process.platform === "win32") {
    const gitBash = "C:\\Program Files\\Git\\bin\\bash.exe";
    if (existsSync(gitBash)) return gitBash;
  }
  return "bash";
}

function makeSandbox(t, { npxScript, ffmpegScript = "#!/usr/bin/env bash\nexit 0\n" } = {}) {
  const root = mkdtempSync(path.join(tmpdir(), "minibar-promo-render-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const binDir = path.join(root, "bin");
  mkdirSync(binDir, { recursive: true });
  cpSync(RENDER_SH, path.join(root, "render.sh"));
  const logFile = path.join(root, "calls.log");
  writeFileSync(logFile, "");

  const npxBody = npxScript ?? `#!/usr/bin/env bash
printf 'npx %s\\n' "$*" >> "$PWD/calls.log"
exit 0
`;
  const npxPath = path.join(binDir, "npx");
  const ffmpegPath = path.join(binDir, "ffmpeg");
  writeFileSync(npxPath, npxBody);
  writeFileSync(ffmpegPath, ffmpegScript);
  if (process.platform !== "win32") {
    chmodSync(npxPath, 0o755);
    chmodSync(ffmpegPath, 0o755);
    chmodSync(path.join(root, "render.sh"), 0o755);
  }

  return {
    root,
    logFile,
    run(args = []) {
      const bash = findBash();
      const env = {
        ...process.env,
        PATH: `${binDir}${path.delimiter}${process.env.PATH ?? ""}`,
      };
      return spawnSync(bash, ["./render.sh", ...args], {
        cwd: root,
        env,
        encoding: "utf8",
      });
    },
  };
}

test("rejects unknown and path-traversal targets before deleting any files (WEB-02)", t => {
  const sandbox = makeSandbox(t);
  const sentinelDir = path.join(sandbox.root, "out", "keep-me");
  const sentinelFile = path.join(sentinelDir, "precious.txt");
  mkdirSync(sentinelDir, { recursive: true });
  mkdirSync(path.join(sandbox.root, "out", "frames"), { recursive: true });
  writeFileSync(sentinelFile, "do not delete");

  const traversal = sandbox.run(["../keep-me"]);
  assert.equal(traversal.status, 2);
  assert.match(traversal.stderr, /Unknown composition/);
  assert.equal(existsSync(sentinelFile), true, "sentinel file outside out/frames must survive");
  assert.equal(readFileSync(sandbox.logFile, "utf8"), "", "npx must not run for invalid target");

  const unknown = sandbox.run(["NotAComposition"]);
  assert.equal(unknown.status, 2);
  assert.match(unknown.stderr, /Unknown composition/);
  assert.equal(readFileSync(sandbox.logFile, "utf8"), "");
});

test("propagates remotion render failure instead of hiding it behind ls (WEB-03)", t => {
  const sandbox = makeSandbox(t, {
    npxScript: `#!/usr/bin/env bash
printf 'npx %s\\n' "$*" >> "$PWD/calls.log"
exit 17
`,
    ffmpegScript: `#!/usr/bin/env bash
printf 'ffmpeg %s\\n' "$*" >> "$PWD/calls.log"
exit 0
`,
  });

  const res = sandbox.run(["Themes"]);
  assert.equal(res.status, 17, res.stderr);
  const log = readFileSync(sandbox.logFile, "utf8");
  assert.match(log, /npx remotion render Themes/);
  assert.doesNotMatch(log, /ffmpeg/, "ffmpeg must not run after frames fails");
});

test("default render invokes the patch notes still and chapters (WEB-04)", t => {
  const sandbox = makeSandbox(t);
  const result = sandbox.run();
  assert.equal(result.status, 0, result.stderr);
  const log = readFileSync(sandbox.logFile, "utf8");
  assert.match(log, /npx remotion still Hero out\/release\/patchnotes\/home.png/);
  assert.match(log, /npx remotion render Chapter-accounts /);
});
