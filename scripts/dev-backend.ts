// Rust 后端开发守护：监听源码变化，自动重新 cargo build 并重启后端二进制。
import fs from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const DEBOUNCE_MS = 350;
const ROOT_WATCH_FILES = new Set(["build.rs", "Cargo.toml", "Cargo.lock"]);

export interface BackendSupervisorOptions {
  env: Record<string, string | undefined>;
}

export interface BackendSupervisor {
  /** 后端进程非预期退出时 resolve，退出码用于结束开发进程。 */
  exited: Promise<number>;
  /** 停止监听、构建与当前后端进程。 */
  stop: () => Promise<void>;
}

export function startBackendSupervisor(options: BackendSupervisorOptions): BackendSupervisor {
  const { env } = options;
  let stopping = false;
  let stopPromise: Promise<void> | null = null;
  let backend: ReturnType<typeof Bun.spawn> | null = null;
  let buildProc: ReturnType<typeof Bun.spawn> | null = null;
  let buildLoop: Promise<void> | null = null;
  let rebuildQueued = false;
  let debounceTimer: ReturnType<typeof setTimeout> | null = null;
  let lastReason = "";
  const watchers: fs.FSWatcher[] = [];
  const watchedDirs = new Set<string>();

  let resolveExited!: (code: number) => void;
  const exited = new Promise<number>((resolve) => {
    resolveExited = resolve;
  });
  let exitResolved = false;
  function notifyUnexpectedExit(code: number) {
    if (stopping || exitResolved) return;
    exitResolved = true;
    resolveExited(code);
  }

  function binaryPath(): string {
    return path.join(root, "target", "debug", process.platform === "win32" ? "subgate.exe" : "subgate");
  }

  function scheduleRebuild(reason: string) {
    if (stopping) return;
    lastReason = reason;
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      void runBuildAndRestart();
    }, DEBOUNCE_MS);
  }

  function watchDirectory(dir: string) {
    if (stopping || watchedDirs.has(dir)) return;
    watchedDirs.add(dir);
    try {
      const watcher = fs.watch(dir, (_event, filename) => {
        if (stopping) return;
        const name = filename ? String(filename) : "";
        const target = name ? path.join(dir, name) : dir;
        scheduleRebuild(path.relative(root, target).replace(/\\/g, "/") || ".");
        if (name) {
          try {
            if (fs.statSync(target).isDirectory()) watchDirectory(target);
          } catch {
            // 文件被删除或正在替换时忽略，当前事件已经触发重建。
          }
        }
      });
      watcher.on("error", (err) => {
        if (!stopping) {
          console.error(`[dev] Rust watch error on ${path.relative(root, dir)}: ${err}`);
        }
      });
      watchers.push(watcher);
    } catch (err) {
      console.error(`[dev] failed to watch ${path.relative(root, dir)}: ${err}`);
      return;
    }
    let entries: fs.Dirent[];
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      if (entry.isDirectory()) watchDirectory(path.join(dir, entry.name));
    }
  }

  try {
    watchDirectory(path.join(root, "server"));
    const rootWatcher = fs.watch(root, (_event, filename) => {
      if (stopping) return;
      const name = filename ? String(filename) : "";
      if (ROOT_WATCH_FILES.has(name)) scheduleRebuild(name);
    });
    rootWatcher.on("error", (err) => {
      if (!stopping) console.error(`[dev] Rust root watch error: ${err}`);
    });
    watchers.push(rootWatcher);
  } catch (err) {
    console.error(`[dev] failed to initialize Rust file watcher: ${err}`);
  }

  async function stopBackend() {
    const current = backend;
    backend = null;
    if (!current) return;
    try {
      current.kill();
    } catch {
      // already exited
    }
    await current.exited.catch(() => 0);
  }

  function spawnBackend() {
    const bin = binaryPath();
    if (!fs.existsSync(bin)) {
      console.error(`[dev] Rust backend binary not found: ${bin}`);
      return;
    }
    const child = Bun.spawn([bin], {
      cwd: root,
      env,
      stdio: ["inherit", "inherit", "inherit"],
    });
    backend = child;
    console.log(`[dev] Rust backend running (pid ${child.pid})`);
    child.exited.then((code) => {
      if (backend !== child) return;
      backend = null;
      if (stopping) return;
      console.error(`[dev] Rust backend exited unexpectedly (code ${code})`);
      notifyUnexpectedExit(code);
    });
  }

  async function runBuildAndRestart(): Promise<void> {
    if (stopping) return;
    if (buildLoop) {
      rebuildQueued = true;
      return;
    }
    buildLoop = (async () => {
      while (!stopping) {
        rebuildQueued = false;
        // Windows 上运行中的 exe 无法被 cargo 覆盖，先停旧进程再构建。
        await stopBackend();
        if (stopping) return;
        console.log(`[dev] Rust backend building (${lastReason || "startup"})...`);
        const build = Bun.spawn(["cargo", "build"], {
          cwd: root,
          env,
          stdio: ["inherit", "inherit", "inherit"],
        });
        buildProc = build;
        const code = await build.exited;
        if (buildProc === build) buildProc = null;
        if (stopping) return;
        if (code !== 0) {
          console.error(`[dev] cargo build failed (exit code ${code}); fix the errors and save to retry`);
          if (!rebuildQueued) return;
          continue;
        }
        spawnBackend();
        if (!rebuildQueued) return;
      }
    })();
    try {
      await buildLoop;
    } finally {
      buildLoop = null;
    }
    if (rebuildQueued && !stopping) {
      rebuildQueued = false;
      void runBuildAndRestart();
    }
  }

  function stop(): Promise<void> {
    if (stopPromise) return stopPromise;
    stopping = true;
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    for (const watcher of watchers.splice(0)) {
      try {
        watcher.close();
      } catch {
        // ignore
      }
    }
    const build = buildProc;
    buildProc = null;
    if (build) {
      try {
        build.kill();
      } catch {
        // already exited
      }
    }
    stopPromise = (async () => {
      await stopBackend();
      if (build) await build.exited.catch(() => 0);
    })();
    return stopPromise;
  }

  void runBuildAndRestart();

  return { exited, stop };
}
