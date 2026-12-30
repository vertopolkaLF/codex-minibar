import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { pathToFileURL } from "node:url";
import { rollup } from "rollup";
import typescript from "@rollup/plugin-typescript";

const directory = await mkdtemp(path.join(tmpdir(), "minibar-streamdeck-tests-"));
try {
  const bundle = await rollup({
    input: { bridge: "src/bridge.ts", render: "src/render.ts", "reset-burst": "src/reset-burst.ts" },
    external: id => id.startsWith("node:"),
    plugins: [typescript({ tsconfig: "./tsconfig.json" })],
  });
  await bundle.write({ dir: directory, entryFileNames: "[name].mjs", format: "es" });
  await bundle.close();
  const result = spawnSync(process.execPath, ["--test", "tests/*.test.mjs"], {
    stdio: "inherit",
    env: {
      ...process.env,
      MINIBAR_BRIDGE_TEST_MODULE: pathToFileURL(path.join(directory, "bridge.mjs")).href,
      MINIBAR_RENDER_TEST_MODULE: pathToFileURL(path.join(directory, "render.mjs")).href,
      MINIBAR_RESET_TEST_MODULE: pathToFileURL(path.join(directory, "reset-burst.mjs")).href,
    },
  });
  process.exitCode = result.status ?? 1;
} finally {
  if (path.dirname(path.resolve(directory)) !== path.resolve(tmpdir()) || !path.basename(directory).startsWith("minibar-streamdeck-tests-")) {
    throw new Error("Unexpected test output directory");
  }
  await rm(directory, { recursive: true, force: true });
}
