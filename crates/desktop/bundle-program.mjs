// Puts the `portable` program where Tauri looks for programs to bundle.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const profile = process.argv[2] ?? "release";
const root = join(import.meta.dirname, "../..");
const target = execFileSync("rustc", ["--print", "host-tuple"], { encoding: "utf8" }).trim();
const suffix = process.platform === "win32" ? ".exe" : "";
const folder = join(import.meta.dirname, "binaries");
mkdirSync(folder, { recursive: true });
copyFileSync(join(root, "target", profile, `portable${suffix}`), join(folder, `portable-${target}${suffix}`));
