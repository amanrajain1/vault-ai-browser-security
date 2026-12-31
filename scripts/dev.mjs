// Compatibility entry point. Never terminate other applications or reclaim a port.
import { spawn } from "node:child_process";
const child = spawn(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js", "dev"], { stdio: "inherit" });
child.on("exit", code => { process.exitCode = code ?? 1; });
