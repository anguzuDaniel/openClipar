import assert from "node:assert/strict";
import test from "node:test";
import { isNewer, updateNpm } from "./update.js";

function fixture({
  current = "0.1.4",
  latest = "0.1.5",
  installed = latest,
  binary = latest,
  failInstall = false,
} = {}) {
  let updated = false;
  const calls = [];
  const messages = [];
  const run = (args) => {
    calls.push(args);
    switch (args[0]) {
      case "root":
        return "/global/node_modules";
      case "list":
        return JSON.stringify({
          dependencies: {
            openclipar: { version: updated ? installed : current },
          },
        });
      case "view":
        return JSON.stringify(latest);
      case "install":
        if (failInstall) throw new Error("Installation failed");
        updated = true;
        return "";
      default:
        throw new Error(`Unexpected npm command: ${args}`);
    }
  };
  const update = () =>
    updateNpm({
      run,
      log: (message) => messages.push(message),
      execute: () => ({ status: 0, stdout: `codex-cli ${binary}\n` }),
    });
  return { update, calls, messages };
}

test("compares stable versions numerically and refuses prereleases", () => {
  assert.equal(isNewer("0.1.10", "0.1.9"), true);
  assert.equal(isNewer("0.1.4", "0.1.5"), false);
  assert.throws(() => isNewer("0.1.5-beta.1", "0.1.4"));
});

test("does not reinstall when npm has no newer release", () => {
  const f = fixture({ latest: "0.1.4" });
  assert.equal(f.update(), false);
  assert.equal(
    f.calls.some((args) => args[0] === "install"),
    false,
  );
  assert.match(f.messages[0], /up to date/);
});

test("does not downgrade a locally newer installation", () => {
  const f = fixture({ current: "0.1.6" });
  assert.equal(f.update(), false);
  assert.equal(
    f.calls.some((args) => args[0] === "install"),
    false,
  );
});

test("installs the exact published version and verifies it", () => {
  const f = fixture();
  assert.equal(f.update(), true);
  assert.deepEqual(
    f.calls.find((args) => args[0] === "install"),
    ["install", "-g", "openclipar@0.1.5", "--prefer-online"],
  );
  assert.match(f.messages.at(-1), /Updated and verified/);
});

test("reports an unchanged package after installation as a failure", () => {
  assert.throws(fixture({ installed: "0.1.4" }).update, /verification failed/);
});

test("rejects a new package containing an older native binary", () => {
  assert.throws(
    fixture({ binary: "0.1.4" }).update,
    /binary verification failed/,
  );
});

test("does not report success when npm installation fails", () => {
  const f = fixture({ failInstall: true });
  assert.throws(f.update, /Installation failed/);
  assert.equal(
    f.messages.some((message) => message.includes("verified")),
    false,
  );
});
