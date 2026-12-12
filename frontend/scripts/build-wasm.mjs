import { execFileSync, spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const frontendRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

let hostTarget;
try {
  const rustcInfo = execFileSync("rustc", ["-vV"], { encoding: "utf8" });
  hostTarget = rustcInfo.match(/^host: (.+)$/m)?.[1];
} catch {
  console.error("rustc is required to build the chordlib WASM package.");
  process.exit(1);
}

if (!hostTarget) {
  console.error("Could not determine the Rust host target for bindgen.");
  process.exit(1);
}

let samplerManifest;
try {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      [
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        "wasm32-unknown-unknown",
        "--manifest-path",
        "crates/chordlib-wasm/Cargo.toml",
      ],
      {
        cwd: frontendRoot,
        encoding: "utf8",
        maxBuffer: 8 * 1024 * 1024,
        stdio: ["ignore", "pipe", "inherit"],
      },
    ),
  );
  samplerManifest = metadata.packages.find(
    ({ name }) => name === "samplerlib",
  )?.manifest_path;
} catch (error) {
  console.error(
    "Could not resolve Cargo dependencies for the browser sampler.",
    error.message,
  );
  process.exit(1);
}

if (!samplerManifest) {
  console.error("Could not locate samplerlib in the Cargo dependency graph.");
  process.exit(1);
}

const supportHeader = resolve(
  dirname(samplerManifest),
  "src/wasm-cxx-support.hpp",
);
const env = { ...process.env };
env.EM_CACHE ||= join(tmpdir(), "worshipviewer-emscripten-cache");
env.CRATE_CC_NO_DEFAULTS = "1";
env.CXX_wasm32_unknown_unknown ||= "em++";
env.CXXFLAGS_wasm32_unknown_unknown = `-fno-exceptions -include "${supportHeader}"`;
env.CXXSTDLIB = "";
delete env.CXXSTDLIB_wasm32_unknown_unknown;
env.CC_SHELL_ESCAPED_FLAGS = "1";
env.BINDGEN_EXTRA_CLANG_ARGS = [
  `--target=${hostTarget}`,
  env.BINDGEN_EXTRA_CLANG_ARGS,
]
  .filter(Boolean)
  .join(" ");

try {
  execFileSync(env.CXX_wasm32_unknown_unknown, ["--version"], {
    env,
    stdio: "ignore",
  });
} catch {
  console.error(
    "Emscripten is required to build the browser sampler; add em++ to PATH.",
  );
  process.exit(1);
}

const build = spawnSync(
  "wasm-pack",
  [
    "build",
    "crates/chordlib-wasm",
    "--target",
    "web",
    "--out-dir",
    "../../packages/chordlib-wasm/pkg",
    "--release",
  ],
  { cwd: frontendRoot, env, stdio: "inherit" },
);

if (build.error) {
  console.error(build.error.message);
  process.exit(1);
}

process.exitCode = build.status ?? 1;
