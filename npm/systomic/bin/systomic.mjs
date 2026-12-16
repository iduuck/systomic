#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import process from "node:process";

const require = createRequire(import.meta.url);

function isMusl() {
  if (process.platform !== "linux") return false;
  try {
    const report = process.report?.getReport?.();
    if (report && typeof report === "object" && "header" in report) {
      const header = /** @type {{ glibcVersionRuntime?: string }} */ (report.header);
      return !header?.glibcVersionRuntime;
    }
  } catch {
    // Fall through to filesystem probe.
  }
  return existsSync("/etc/alpine-release");
}

function platformPackage() {
  const { platform, arch } = process;
  if (platform === "darwin" && arch === "arm64") {
    return { pkg: "@systomic/darwin-arm64", exe: "systomic" };
  }
  if (platform === "darwin" && arch === "x64") {
    return { pkg: "@systomic/darwin-x64", exe: "systomic" };
  }
  if (platform === "linux" && arch === "x64") {
    return {
      pkg: isMusl() ? "@systomic/linux-x64-musl" : "@systomic/linux-x64-gnu",
      exe: "systomic",
    };
  }
  if (platform === "linux" && arch === "arm64") {
    return {
      pkg: isMusl() ? "@systomic/linux-arm64-musl" : "@systomic/linux-arm64-gnu",
      exe: "systomic",
    };
  }
  if (platform === "win32" && arch === "x64") {
    return { pkg: "@systomic/win32-x64-msvc", exe: "systomic.exe" };
  }
  if (platform === "win32" && arch === "arm64") {
    return { pkg: "@systomic/win32-arm64-msvc", exe: "systomic.exe" };
  }
  return null;
}

function resolveBinary() {
  const override = process.env.SYSTOMIC_BINARY;
  if (override) {
    if (!existsSync(override)) {
      console.error(`systomic: SYSTOMIC_BINARY does not exist: ${override}`);
      process.exit(2);
    }
    return override;
  }

  const target = platformPackage();
  if (!target) {
    console.error(
      `systomic: unsupported platform ${process.platform}-${process.arch}.\n` +
        `Supported targets: darwin (arm64, x64), linux gnu/musl (x64, arm64), win32 (x64, arm64).`,
    );
    process.exit(2);
  }

  try {
    return require.resolve(`${target.pkg}/bin/${target.exe}`);
  } catch {
    console.error(
      `systomic: could not locate platform binary package "${target.pkg}".\n` +
        `Make sure optionalDependencies were installed (avoid --no-optional / --omit=optional) ` +
        `and that you installed on the same OS/architecture (${process.platform}-${process.arch}).`,
    );
    process.exit(2);
  }
}

const bin = resolveBinary();
const result = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });

if (result.error) {
  console.error(`systomic: failed to launch ${bin}: ${result.error.message}`);
  process.exit(2);
}

if (result.signal) {
  process.kill(process.pid, result.signal);
}

process.exit(result.status ?? 1);
