// Packs the standalone Rust `systomic` v1 npm packages into `dist-next/`.
//
// Outputs:
// - `dist-next/systomic/`              — wrapper package with `bin/systomic.mjs`, `schema.json`, and `optionalDependencies`
// - `dist-next/<pkg-dir>/`             — one native binary package per available platform target
//
// Usage:
//   node scripts/pack-next.ts                                   # local host binary from target/release/systomic
//   node scripts/pack-next.ts --version 1.0.0-alpha.0 --binaries artifacts/
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export interface PlatformTarget {
  /** Rust target triple. */
  triple: string;
  /** npm package name under `@systomic/`. */
  pkgName: string;
  /** Directory name inside `dist-next/` (flat, filesystem-safe). */
  dirName: string;
  os: string[];
  cpu: string[];
  libc?: string[];
  exe: "systomic" | "systomic.exe";
}

export const PLATFORM_TARGETS: PlatformTarget[] = [
  {
    triple: "aarch64-apple-darwin",
    pkgName: "@systomic/darwin-arm64",
    dirName: "darwin-arm64",
    os: ["darwin"],
    cpu: ["arm64"],
    exe: "systomic",
  },
  {
    triple: "x86_64-apple-darwin",
    pkgName: "@systomic/darwin-x64",
    dirName: "darwin-x64",
    os: ["darwin"],
    cpu: ["x64"],
    exe: "systomic",
  },
  {
    triple: "x86_64-unknown-linux-gnu",
    pkgName: "@systomic/linux-x64-gnu",
    dirName: "linux-x64-gnu",
    os: ["linux"],
    cpu: ["x64"],
    libc: ["glibc"],
    exe: "systomic",
  },
  {
    triple: "aarch64-unknown-linux-gnu",
    pkgName: "@systomic/linux-arm64-gnu",
    dirName: "linux-arm64-gnu",
    os: ["linux"],
    cpu: ["arm64"],
    libc: ["glibc"],
    exe: "systomic",
  },
  {
    triple: "x86_64-unknown-linux-musl",
    pkgName: "@systomic/linux-x64-musl",
    dirName: "linux-x64-musl",
    os: ["linux"],
    cpu: ["x64"],
    libc: ["musl"],
    exe: "systomic",
  },
  {
    triple: "aarch64-unknown-linux-musl",
    pkgName: "@systomic/linux-arm64-musl",
    dirName: "linux-arm64-musl",
    os: ["linux"],
    cpu: ["arm64"],
    libc: ["musl"],
    exe: "systomic",
  },
  {
    triple: "x86_64-pc-windows-msvc",
    pkgName: "@systomic/win32-x64-msvc",
    dirName: "win32-x64-msvc",
    os: ["win32"],
    cpu: ["x64"],
    exe: "systomic.exe",
  },
  {
    triple: "aarch64-pc-windows-msvc",
    pkgName: "@systomic/win32-arm64-msvc",
    dirName: "win32-arm64-msvc",
    os: ["win32"],
    cpu: ["arm64"],
    exe: "systomic.exe",
  },
];

export function detectHostTarget(): PlatformTarget {
  const { platform, arch } = process;
  let isMusl = false;
  if (platform === "linux") {
    try {
      const report = process.report?.getReport?.() as { header?: { glibcVersionRuntime?: string } } | undefined;
      isMusl = !report?.header?.glibcVersionRuntime;
    } catch {
      isMusl = existsSync("/etc/alpine-release");
    }
  }
  const match = PLATFORM_TARGETS.find((t) => {
    if (!t.os.includes(platform) || !t.cpu.includes(arch)) return false;
    if (platform === "linux") {
      return isMusl ? t.libc?.includes("musl") : t.libc?.includes("glibc");
    }
    return true;
  });
  if (!match) {
    throw new Error(`Unsupported host platform: ${platform}-${arch}`);
  }
  return match;
}

function readCargoWorkspaceVersion(root: string): string {
  const cargoToml = readFileSync(path.join(root, "Cargo.toml"), "utf8");
  const match = /^version\s*=\s*"([^"]+)"/m.exec(cargoToml);
  if (!match?.[1]) throw new Error("Could not read workspace version from Cargo.toml");
  return match[1];
}

function parseArgs(argv: string[]) {
  let version: string | null = null;
  let binariesDir: string | null = null;
  let requireAll = false;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--version" && argv[i + 1]) {
      version = argv[++i]!;
    } else if (arg === "--binaries" && argv[i + 1]) {
      binariesDir = argv[++i]!;
    } else if (arg === "--require-all") {
      requireAll = true;
    }
  }
  return { version, binariesDir, requireAll };
}

function locateBinary(root: string, target: PlatformTarget, binariesDir: string | null, host: PlatformTarget): string | null {
  if (binariesDir) {
    // Support either `<binariesDir>/<triple>/<exe>` or `<binariesDir>/systomic-<triple>/<exe>`
    const candidates = [
      path.join(binariesDir, target.triple, target.exe),
      path.join(binariesDir, `systomic-${target.triple}`, target.exe),
      path.join(binariesDir, target.dirName, target.exe),
    ];
    for (const candidate of candidates) {
      if (existsSync(candidate)) return candidate;
    }
    return null;
  }

  // Local mode: look in target/<triple>/release/<exe>, or target/release/<exe> for the current host
  const crossPath = path.join(root, "target", target.triple, "release", target.exe);
  if (existsSync(crossPath)) return crossPath;
  if (target.triple === host.triple) {
    const hostPath = path.join(root, "target", "release", target.exe);
    if (existsSync(hostPath)) return hostPath;
  }
  return null;
}

function main() {
  const root = path.resolve(import.meta.dirname, "..");
  const outRoot = path.join(root, "dist-next");
  const rootPkg = JSON.parse(readFileSync(path.join(root, "package.json"), "utf8")) as {
    description: string;
    keywords: string[];
    bugs: unknown;
    repository: unknown;
    license: string;
    author?: unknown;
  };
  const { version: cliVersion, binariesDir, requireAll } = parseArgs(process.argv.slice(2));
  const version = cliVersion ?? readCargoWorkspaceVersion(root);
  const host = detectHostTarget();

  rmSync(outRoot, { recursive: true, force: true });
  mkdirSync(outRoot, { recursive: true });

  const packagedTargets: PlatformTarget[] = [];
  let hostBinaryPath: string | null = null;

  for (const target of PLATFORM_TARGETS) {
    const binPath = locateBinary(root, target, binariesDir, host);
    if (!binPath) {
      if (requireAll) {
        throw new Error(`Missing required binary for ${target.triple} (${target.pkgName})`);
      }
      continue;
    }

    if (target.triple === host.triple) hostBinaryPath = binPath;

    const pkgDir = path.join(outRoot, target.dirName);
    const binDir = path.join(pkgDir, "bin");
    mkdirSync(binDir, { recursive: true });

    const destBin = path.join(binDir, target.exe);
    copyFileSync(binPath, destBin);
    if (target.exe === "systomic") chmodSync(destBin, 0o755);

    copyFileSync(path.join(root, "LICENSE"), path.join(pkgDir, "LICENSE"));

    const platformPkg: Record<string, unknown> = {
      name: target.pkgName,
      version,
      description: `Prebuilt native systomic binary for ${target.triple}`,
      license: rootPkg.license,
      repository: rootPkg.repository,
      homepage: "https://next.systomic.dev",
      bugs: rootPkg.bugs,
      os: target.os,
      cpu: target.cpu,
      ...(target.libc ? { libc: target.libc } : {}),
      files: ["bin", "LICENSE"],
      preferUnplugged: true,
      publishConfig: { access: "public" },
    };
    writeFileSync(path.join(pkgDir, "package.json"), `${JSON.stringify(platformPkg, null, 2)}\n`);
    packagedTargets.push(target);
  }

  if (packagedTargets.length === 0) {
    throw new Error("No built systomic binaries found. Run `cargo build --release --bin systomic` first.");
  }

  // Main `systomic` wrapper package
  const mainDir = path.join(outRoot, "systomic");
  const mainBinDir = path.join(mainDir, "bin");
  mkdirSync(mainBinDir, { recursive: true });

  const launcherSrc = path.join(root, "npm/systomic/bin/systomic.mjs");
  const launcherDest = path.join(mainBinDir, "systomic.mjs");
  copyFileSync(launcherSrc, launcherDest);
  chmodSync(launcherDest, 0o755);

  // Generate fresh JSON Schema if host binary is executable, otherwise copy site/public/schema.json
  const schemaDest = path.join(mainDir, "schema.json");
  if (hostBinaryPath) {
    const schema = execFileSync(hostBinaryPath, ["schema"], { encoding: "utf8" });
    writeFileSync(schemaDest, schema);
  } else {
    copyFileSync(path.join(root, "site/public/schema.json"), schemaDest);
  }

  for (const file of ["README.md", "LICENSE"]) {
    copyFileSync(path.join(root, file), path.join(mainDir, file));
  }

  const optionalDependencies: Record<string, string> = {};
  for (const target of PLATFORM_TARGETS) {
    optionalDependencies[target.pkgName] = version;
  }

  const mainPkg = {
    name: "systomic",
    version,
    description: "Standalone design-system linter for JS/TS/JSX and CSS/SCSS — powered by Oxc and Raffia.",
    keywords: [
      "systomic",
      "design-system",
      "linter",
      "rust",
      "oxc",
      "tailwind",
      "css",
      "accessibility",
    ],
    homepage: "https://next.systomic.dev",
    bugs: rootPkg.bugs,
    repository: rootPkg.repository,
    license: rootPkg.license,
    ...(rootPkg.author ? { author: rootPkg.author } : {}),
    type: "module",
    bin: {
      systomic: "./bin/systomic.mjs",
    },
    exports: {
      "./schema.json": "./schema.json",
      "./package.json": "./package.json",
    },
    files: ["bin", "schema.json", "README.md", "LICENSE"],
    engines: {
      node: ">=20",
    },
    optionalDependencies,
    publishConfig: {
      access: "public",
    },
  };
  writeFileSync(path.join(mainDir, "package.json"), `${JSON.stringify(mainPkg, null, 2)}\n`);

  console.log(
    `Packed systomic@${version} into dist-next/ with ${packagedTargets.length} platform package(s): ${packagedTargets.map((t) => t.pkgName).join(", ")}`,
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  main();
}
