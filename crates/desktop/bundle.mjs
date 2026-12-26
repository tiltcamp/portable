// Builds the desktop app around a `portable` program that is already built.
//   node bundle.mjs              the app and its installer, for this computer
//   node bundle.mjs --release    the same with license notices, for $TARGET
//   node bundle.mjs --prepare    only what compiling needs, from a debug build
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const mode = process.argv[2];
const built = join(import.meta.dirname, "../../target");
const host = execFileSync("rustc", ["--print", "host-tuple"], { encoding: "utf8" }).trim();
const target = process.env.TARGET || host;
const suffix = target.includes("windows") ? ".exe" : "";
const folder =
  mode === "--release" ? join(built, target, "release") : join(built, mode === "--prepare" ? "debug" : "release");

// Tauri looks for programs to bundle under this name.
mkdirSync(join(import.meta.dirname, "binaries"), { recursive: true });
copyFileSync(join(folder, `portable${suffix}`), join(import.meta.dirname, "binaries", `portable-${target}${suffix}`));

if (mode !== "--prepare") {
  const release = ["--config", "release.conf.json", "--target", target];
  // The release workflow signs the Mac app, then makes the disk image from it.
  if (target.includes("apple")) release.push("--bundles", "app");
  execFileSync("tauri", ["build", ...(mode === "--release" ? release : []), "--", "--locked"], {
    cwd: import.meta.dirname,
    stdio: "inherit",
    shell: process.platform === "win32",
  });
}
