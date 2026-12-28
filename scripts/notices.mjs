// Writes the notices for everything compiled into the binary, on every platform.
// Usage: node scripts/notices.mjs <cargo-about JSON> <output folder>
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const [aboutFile, out] = process.argv.slice(2);
const run = (command, args) =>
  execFileSync(command, args, { encoding: "utf8", maxBuffer: 1 << 28 }).trim();
const read = (file) => readFileSync(file, "utf8");

const about = JSON.parse(read(aboutFile));
const platforms = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"];
// One at a time: Cargo 1.101 crashes when given all three.
const metadata = (platform) =>
  JSON.parse(run("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", platform]));
const packages = [
  ...new Map(platforms.flatMap((p) => metadata(p).packages).map((p) => [p.id, p])).values(),
];
const sections = [];
const add = (names, license, text) => {
  if (!text?.trim()) throw new Error(`no license text for ${names}`);
  sections.push(`${names.join("\n")}\n\nLicense: ${license}\n\n${text.trim()}`);
};

// C code that Rust packages carry inside them, which cargo-about doesn't look at.
const vendored = [
  ["SQLCipher", "BSD-3-Clause", "sqlcipher-src", "sqlcipher/LICENSE-sqlcipher"],
  ["LibTomCrypt", "WTFPL", "sqlcipher-src", "sqlcipher/LICENSE-libtomcrypt"],
  ["OpenSSL (Linux and Windows)", "Apache-2.0", "openssl-src", "openssl/LICENSE.txt"],
  ["D-Bus (Linux), used under the Academic Free License", "AFL-2.1", "libdbus-sys", "vendor/dbus/COPYING"],
];
for (const [name, license, crate, file] of vendored) {
  const found = packages.filter((p) => p.name === crate);
  if (found.length !== 1) throw new Error(`expected one ${crate}, found ${found.length}`);
  add([name], license, read(join(dirname(found[0].manifest_path), file)));
}

// This one leaves its license out of the package.
add(["Microsoft WebView2 loader (Windows)"], "BSD-3-Clause", read("scripts/licenses/webview2-loader.txt"));

// Copied into ui/src/ui.
add(["Lucide  https://lucide.dev"], "ISC", read("scripts/licenses/lucide.txt"));
add(["Lobe Icons  https://github.com/lobehub/lobe-icons"], "MIT", read("scripts/licenses/lobe-icons.txt"));
add(["Simple Icons  https://simpleicons.org"], "CC0-1.0", read("scripts/licenses/simple-icons.txt"));
// Vite only lists JavaScript packages.
add(["Atkinson Hyperlegible Next  https://github.com/googlefonts/atkinson-hyperlegible-next"], "OFL-1.1",
  read("ui/node_modules/@fontsource-variable/atkinson-hyperlegible-next/LICENSE"));

for (const { id, text, used_by } of about.licenses) {
  const names = used_by.map(({ crate }) => `${crate.name} ${crate.version}  ${crate.repository ?? ""}`.trim());
  add([...new Set(names)].sort(), id, text);
}

// The Apache license asks for NOTICE files to be passed on.
const used = new Set(about.licenses.flatMap((l) => l.used_by.map(({ crate }) => crate.id)));
for (const p of packages.filter((p) => used.has(p.id))) {
  const folder = dirname(p.manifest_path);
  for (const file of readdirSync(folder).filter((f) => /^notice/i.test(f)))
    add([`${p.name} ${p.version}`], "notice", read(join(folder, file)));
}

for (const { name, version, identifier, text } of JSON.parse(read("ui/dist/licenses.json")))
  add([`${name} ${version}  https://www.npmjs.com/package/${name}`], identifier, text);

const rule = `\n\n${"=".repeat(80)}\n\n`;
const intro = `Portable includes the software below. Its source code is at the links shown,
or at https://crates.io/crates/<name>. SQLite, also included, is in the public domain.
The Rust standard library's notices are in RUST-LIBRARY-NOTICES.html.`;
mkdirSync(out, { recursive: true });
writeFileSync(join(out, "THIRD-PARTY-NOTICES.txt"), [intro, ...sections].join(rule) + "\n");
copyFileSync(
  join(run("rustc", ["--print", "sysroot"]), "share/doc/rust/COPYRIGHT-library.html"),
  join(out, "RUST-LIBRARY-NOTICES.html"),
);
console.log(`${sections.length} notices written to ${out}`);
