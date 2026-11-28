import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");
// CI passes an installed package's binary; locally a debug build is made.
const app =
  process.env.WOP_E2E_APP ??
  path.join(root, "src-tauri/target/debug/write-of-passage");
const tauriDriver =
  process.env.TAURI_DRIVER ??
  path.join(os.homedir(), ".cargo/bin/tauri-driver");

// One throwaway profile per run, shared by the launcher and its workers.
// An empty value counts as unset, so the app can never fall back to the
// real HOME and XDG folders.
if (!process.env.WOP_E2E_HOME) {
  process.env.WOP_E2E_HOME = fs.mkdtempSync(path.join(os.tmpdir(), "wop-e2e-"));
}
const home = process.env.WOP_E2E_HOME;
const tmp = fs.realpathSync(os.tmpdir());
if (
  !path.isAbsolute(home) ||
  !fs.realpathSync(home).startsWith(tmp + path.sep)
) {
  throw new Error(`WOP_E2E_HOME must be a folder inside ${tmp}, not ${home}`);
}

let driver: ChildProcess | undefined;

async function waitForPort(port: number, timeoutMs = 10_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const open = await new Promise<boolean>((resolve) => {
      const socket = net.connect(port, "127.0.0.1", () => {
        socket.end();
        resolve(true);
      });
      socket.on("error", () => resolve(false));
    });
    if (open) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`tauri-driver didn't start on port ${port}`);
}

export const config: WebdriverIO.Config = {
  runner: "local",
  specs: ["./**/*.e2e.ts"],
  maxInstances: 1,
  hostname: "127.0.0.1",
  port: 4444,
  capabilities: [
    { "tauri:options": { application: app } } as WebdriverIO.Capabilities,
  ],
  logLevel: "warn",
  // Cold CI runners can take over the 5 s default to render the first screen.
  waitforTimeout: 30_000,
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { ui: "bdd", timeout: 60_000 },

  onPrepare() {
    if (process.env.WOP_E2E_APP || process.env.WOP_E2E_SKIP_BUILD) return;
    const build = spawnSync(
      "pnpm",
      ["tauri", "build", "--debug", "--no-bundle"],
      {
        cwd: root,
        stdio: "inherit",
      },
    );
    // WebdriverIO only logs errors thrown here, so stop the run explicitly
    // rather than testing a stale binary.
    if (build.status !== 0) {
      console.error("Building the app failed; not running the e2e tests.");
      process.exit(1);
    }
  },

  async beforeSession() {
    driver = spawn(tauriDriver, [], {
      stdio: [null, process.stdout, process.stderr],
      env: {
        ...process.env,
        HOME: home,
        XDG_CONFIG_HOME: path.join(home, "config"),
        XDG_DATA_HOME: path.join(home, "data"),
        XDG_STATE_HOME: path.join(home, "state"),
      },
    });
    await waitForPort(4444);
  },

  afterSession() {
    driver?.kill();
  },

  onComplete() {
    fs.rmSync(home, { recursive: true, force: true });
  },
};
