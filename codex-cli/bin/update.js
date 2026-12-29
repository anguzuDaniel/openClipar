#!/usr/bin/env node
// Verified updates for npm-managed installations. No update runs on import.
import { spawnSync } from "node:child_process";
import { realpathSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export function runNpm(args) {
  // Windows npm.cmd cannot be executed directly without a shell. Invoke npm's
  // JS entrypoint with the current Node installation instead.
  const npmCli =
    process.platform === "win32"
      ? path.join(
          path.dirname(process.execPath),
          "node_modules/npm/bin/npm-cli.js",
        )
      : path.resolve(
          path.dirname(process.execPath),
          "../lib/node_modules/npm/bin/npm-cli.js",
        );
  const result = spawnSync(process.execPath, [npmCli, ...args], {
    encoding: "utf8",
    timeout: 300_000,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      result.stderr?.trim() || `npm exited with status ${result.status}`,
    );
  }
  return result.stdout.trim();
}

export function isNewer(latest, current) {
  const parse = (version) => {
    if (!/^\d+\.\d+\.\d+$/.test(version)) {
      throw new Error(`Expected a stable release version, received ${version}`);
    }
    return version.split(".").map(Number);
  };
  const a = parse(latest);
  const b = parse(current);
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return a[i] > b[i];
  }
  return false;
}

export function updateNpm({
  run = runNpm,
  log = console.log,
  packageRoot,
  execute = spawnSync,
} = {}) {
  const root = run(["root", "-g"]);
  const installedRoot = path.join(root, "openclipar");
  if (
    packageRoot &&
    realpathSync(installedRoot) !== realpathSync(packageRoot)
  ) {
    throw new Error(
      "This openclipar is not owned by the active npm installation. Check `which -a openclipar` and your Node/PATH configuration.",
    );
  }
  const readVersion = () => {
    const packages = JSON.parse(
      run(["list", "-g", "openclipar", "--depth=0", "--json"]),
    );
    const version = packages.dependencies?.openclipar?.version;
    if (!version)
      throw new Error("No global npm installation of openclipar was found.");
    return version;
  };
  const current = readVersion();
  const latest = JSON.parse(
    run(["view", "openclipar@latest", "version", "--json", "--prefer-online"]),
  );
  if (!isNewer(latest, current)) {
    log(
      `openClipar ${current} is up to date (npm latest: ${latest}). A local version bump is not available until it is published.`,
    );
    return false;
  }
  log(`Updating openClipar ${current} → ${latest}...`);
  run(["install", "-g", `openclipar@${latest}`, "--prefer-online"]);
  const installed = readVersion();
  if (installed !== latest) {
    throw new Error(
      `Update verification failed: expected ${latest}, found ${installed}.`,
    );
  }
  // Verify the actual native binary too: a package can accidentally bundle an
  // older binary even when its package.json version is correct.
  const launcher = path.join(installedRoot, "bin", "codex.js");
  const result = execute(process.execPath, [launcher, "--version"], {
    encoding: "utf8",
    timeout: 30_000,
  });
  if (
    result.status !== 0 ||
    result.stdout?.trim().split(/\s+/).at(-1) !== latest
  ) {
    throw new Error(
      `Package updated, but binary verification failed: ${result.stdout?.trim() || result.stderr?.trim() || result.error?.message}. Check the published platform package.`,
    );
  }
  log(
    `Updated and verified openClipar ${latest}. Restart any running sessions.`,
  );
  return true;
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const args = process.argv.slice(2);
  if (args.some((arg) => arg !== "--watch")) {
    console.error(
      "Usage: openclipar-auto-update [--watch]\n--watch checks immediately and then every 24 hours. Stop with Ctrl-C.",
    );
    process.exitCode = 1;
  } else {
    do {
      try {
        updateNpm();
      } catch (error) {
        console.error(`openClipar update failed: ${error.message}`);
        if (!args.includes("--watch")) process.exitCode = 1;
      }
      if (!args.includes("--watch")) break;
      await new Promise((resolve) => setTimeout(resolve, 24 * 60 * 60 * 1000));
    } while (true);
  }
}
