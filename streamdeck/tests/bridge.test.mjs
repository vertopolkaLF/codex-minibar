import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { once } from "node:events";

const { BridgeUnavailableError, MinibarBridge, request } = await import(process.env.MINIBAR_BRIDGE_TEST_MODULE);

test("malformed bridge data rejects the request instead of hanging refresh (EXT-01)", { timeout: 3000 }, async t => {
  const server = net.createServer(socket => socket.end("{broken\n"));
  server.listen(0, "127.0.0.1");
  t.after(() => server.close());
  await once(server, "listening");
  await assert.rejects(
    request({ host: "127.0.0.1", port: server.address().port, token: "test", executable: "" }, { op: "snapshot" }),
    SyntaxError,
  );
});

test("multibyte UTF-8 ids split across TCP chunks decode intact (EXT-02)", { timeout: 3000 }, async t => {
  const payload = Buffer.from(`${JSON.stringify({ type: "snapshot", ok: true, id: "group:claude:Работа" })}\n`, "utf8");
  const cyrillicOffset = payload.indexOf(Buffer.from("Работа", "utf8"));
  assert.ok(cyrillicOffset > 0);
  // Split right inside the two-byte UTF-8 sequence for 'Р'.
  const splitAt = cyrillicOffset + 1;

  const server = net.createServer(socket => {
    socket.once("data", () => {
      socket.write(payload.subarray(0, splitAt));
      setTimeout(() => socket.end(payload.subarray(splitAt)), 10);
    });
  });
  server.listen(0, "127.0.0.1");
  t.after(() => server.close());
  await once(server, "listening");

  const response = await request(
    { host: "127.0.0.1", port: server.address().port, token: "test", executable: "" },
    { op: "snapshot" },
  );
  assert.equal(response.id, "group:claude:Работа");
});

function isolatedBridge(t, port, invalidExecutable = false) {
  const root = mkdtempSync(path.join(tmpdir(), "minibar-bridge-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const key of ["APPDATA", "LOCALAPPDATA"]) {
    const previous = process.env[key];
    process.env[key] = root;
    t.after(() => {
      if (previous === undefined) delete process.env[key];
      else process.env[key] = previous;
    });
  }

  const configDir = path.join(root, "Codex Minibar", "Codex Minibar", "config");
  mkdirSync(configDir, { recursive: true });
  // A directory exists but cannot be launched as a process.
  const executable = invalidExecutable ? configDir : "";
  writeFileSync(
    path.join(configDir, "streamdeck-bridge.json"),
    JSON.stringify({ protocol: 1, host: "127.0.0.1", port, token: "test", executable }),
  );
  return new MinibarBridge();
}

test("openPopup operational rejection is not misclassified as BridgeUnavailableError (EXT-06)", { timeout: 3000 }, async t => {
  const server = net.createServer(socket => {
    socket.once("data", () => {
      socket.end(`${JSON.stringify({ type: "error", ok: false, error: "unknown provider: work" })}\n`);
    });
  });
  server.listen(0, "127.0.0.1");
  t.after(() => server.close());
  await once(server, "listening");

  const bridge = isolatedBridge(t, server.address().port);
  await assert.rejects(
    bridge.openPopup("work"),
    error => {
      assert.ok(error instanceof Error);
      assert.ok(!(error instanceof BridgeUnavailableError), "operational rejection must not be BridgeUnavailableError");
      assert.match(error.message, /unknown provider: work/);
      return true;
    },
  );
});

test("launchMinibar returns false cleanly when spawn target cannot be executed (EXT-07)", { timeout: 3000 }, async t => {
  const bridge = isolatedBridge(t, 1, true);
  assert.equal(await bridge.launchMinibar(), false);
});
