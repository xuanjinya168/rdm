// 从 CHANGELOG.md 提取指定版本小节，生成 GitHub Release 说明。
//
// 之所以用 Node 生成而不是在 workflow 里内联 PowerShell 字符串：
// PowerShell 双引号里的 `r 会被解析成回车符，曾把 `rdm-v0.3.1-...` 破坏成
// `dm-v0.3.1-...` 并发布出去。写入文件后交给 `gh release create --notes-file`
// 可以彻底避免这层转义。
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_REPO = "xuanjinya168/rdm";
const ASSET_EXTENSIONS = [".exe", ".zip", ".msi", ".txt"];

/** 当前双产物发布方式的默认资产（0.3.1 起）。 */
export const DEFAULT_ASSETS = [
  "rdm-v{version}-windows-x64-setup.exe",
  "rdm-v{version}-windows-x64-portable.zip",
  "SHA256SUMS.txt",
];

const ASSET_DESCRIPTIONS = [
  [/windows-x64-setup\.exe$/, "安装版（推荐）：用户级安装到 `%LOCALAPPDATA%\\Programs\\RDM`，支持软件内自动更新"],
  [/windows-x64-portable\.zip$/, "便携版：解压后直接运行 `rdm-desktop.exe`"],
  [/^SHA256SUMS\.txt$/, "产物校验和，可用 `Get-FileHash` 核对"],
  [/\.exe$/, "Windows 可执行文件，直接运行"],
  [/\.zip$/, "压缩包，解压后运行"],
  [/\.msi$/, "Windows 安装包（MSI）"],
];

/** 解析 CHANGELOG 中所有版本小节，返回按文件顺序排列的 `{ version, body }`。 */
export function parseSections(changelog) {
  const lines = changelog.split(/\r?\n/);
  const sections = [];
  let current = null;
  for (const line of lines) {
    const heading = /^##\s+(.+?)\s*$/.exec(line);
    if (heading) {
      // 形如 `0.3.2（2026-12-01）`，只取版本号部分。
      const version = /^v?(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.]+)?)/.exec(heading[1]);
      current = version ? { version: version[1], lines: [] } : null;
      if (current) sections.push(current);
      continue;
    }
    if (current) current.lines.push(line);
  }
  return sections.map((section) => ({
    version: section.version,
    body: section.lines.join("\n").trim(),
  }));
}

/** 取出某个版本的说明正文，缺失或为空时报错（Release 必须带说明）。 */
export function extractSection(changelog, version) {
  const wanted = String(version).trim().replace(/^v/, "");
  const sections = parseSections(changelog);
  const index = sections.findIndex((section) => section.version === wanted);
  assert.ok(index >= 0, `CHANGELOG.md 中找不到版本 ${wanted} 的小节`);
  const body = sections[index].body;
  assert.ok(body.length > 0, `CHANGELOG.md 中版本 ${wanted} 的小节为空`);
  return { body, index, sections };
}

/**
 * 选择 compare 链接的基線。
 *
 * CHANGELOG 里可能存在从未打 tag 的版本小节（例如只有 0.2.1 和 0.3.0 两个 tag，
 * 中间却有 0.2.2 小节），直接用它做 compare 会 404。因此优先回退到最近一个真实存在的 tag。
 */
export function resolveCompareBase({ sections, version, tags = [], from = "" }) {
  if (from) return String(from).trim().replace(/^v/, "");
  const index = sections.findIndex((section) => section.version === version);
  assert.ok(index >= 0, `CHANGELOG.md 中找不到版本 ${version} 的小节`);
  const candidates = sections.slice(index + 1).map((section) => section.version);
  if (tags.length === 0) return candidates[0] ?? null;
  const normalized = new Set(tags.map((tag) => String(tag).trim().replace(/^v/, "")));
  return candidates.find((candidate) => normalized.has(candidate)) ?? null;
}

function describeAsset(name) {
  const match = ASSET_DESCRIPTIONS.find(([pattern]) => pattern.test(name));
  return match ? match[1] : "发布产物";
}

/**
 * 用实际构建产物作为资产列表，避免说明里出现不存在的下载链接。
 * 只收录顶层的发布文件（排除 stage 目录与临时文件）。
 */
export function assetsFromDir(dir) {
  const names = readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => entry.name)
    .filter((name) => ASSET_EXTENSIONS.some((extension) => name.toLowerCase().endsWith(extension)))
    // 校验和放最后，其余按字母序保证输出稳定。
    .sort((a, b) => {
      const sums = Number(a === "SHA256SUMS.txt") - Number(b === "SHA256SUMS.txt");
      return sums !== 0 ? sums : a.localeCompare(b);
    });
  assert.ok(names.length > 0, `${dir} 中没有可用于发布的产物`);
  return names;
}

/**
 * 汇总可用的 tag 列表：本地优先，本地缺少候选版本时再问远端。
 *
 * 返回 `{ tags, unresolved }`；`unresolved` 为 true 表示拿不到可信的 tag 信息，
 * 此时应显式降级并告警，而不是悄悄生成一个 commits 链接。
 */
export function collectTags({ cwd, repo = DEFAULT_REPO, sections = [], version = "" } = {}) {
  const local = tagsFromGit(cwd);
  const index = sections.findIndex((section) => section.version === version);
  const earlier = index >= 0 ? sections.slice(index + 1).map((section) => section.version) : [];
  const normalize = (tag) => String(tag).trim().replace(/^v/, "");
  const localSet = new Set(local.map(normalize));

  // 本地已包含任一个更早版本，说明 tag 信息够用（浅克隆只带当前 tag）。
  if (earlier.some((candidate) => localSet.has(candidate))) {
    return { tags: local, unresolved: false };
  }

  const remote = tagsFromRemote({ cwd, repo });
  if (remote.length === 0) {
    return { tags: local, unresolved: true };
  }
  return { tags: [...new Set([...local, ...remote])], unresolved: false };
}

export function tagsFromGit(cwd) {
  try {
    const output = execFileSync("git", ["tag", "--list"], { cwd, encoding: "utf8" });
    return output
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
  } catch {
    return [];
  }
}

/**
 * 读取可用于 compare 的 tag 列表。
 *
 * 浅克隆（默认 `fetch-depth: 1`）只包含当前 tag，会让 compare 基线误判为缺失并降级成
 * commits 链接。因此当本地 tag 数量不足或缺少候选版本时，改问远端。
 */
export function tagsFromRemote({ cwd, repo = DEFAULT_REPO, timeout = 20_000 } = {}) {
  const candidates = [
    ["git", ["ls-remote", "--tags", "--refs", "origin"]],
    ["git", ["ls-remote", "--tags", "--refs", `https://github.com/${repo}.git`]],
  ];
  for (const [command, args] of candidates) {
    try {
      const output = execFileSync(command, args, {
        cwd,
        encoding: "utf8",
        timeout,
        stdio: ["ignore", "pipe", "ignore"],
      });
      const tags = output
        .split(/\r?\n/)
        .map((line) => line.split("\t")[1])
        .filter(Boolean)
        .map((ref) => ref.replace(/^refs\/tags\//, "").replace(/\^\{\}$/, ""))
        .filter(Boolean);
      if (tags.length > 0) return tags;
    } catch {
      // 离线或没有权限时继续尝试下一种方式。
    }
  }
  return [];
}

/** 生成完整 Release 说明：CHANGELOG 小节 + 产物下载表 + 对比链接。 */
export function buildNotes({
  version,
  repo = DEFAULT_REPO,
  body,
  compareBase = null,
  assets = DEFAULT_ASSETS,
}) {
  const tag = `v${version}`;
  const base = `https://github.com/${repo}/releases/download/${tag}`;
  const names = assets.map((asset) => asset.replaceAll("{version}", version));

  const lines = [`## RDM ${tag}`, "", body.trim(), "", "### 下载", ""];
  lines.push("| 产物 | 说明 |", "| --- | --- |");
  for (const name of names) {
    lines.push(`| [${name}](${base}/${name}) | ${describeAsset(name)} |`);
  }
  lines.push("", "### 完整变更", "");
  lines.push(
    compareBase
      ? `https://github.com/${repo}/compare/v${compareBase}...${tag}`
      : `https://github.com/${repo}/commits/${tag}`,
  );
  return `${lines.join("\n")}\n`;
}

function parseArgs(argv) {
  const options = {
    version: "",
    repo: DEFAULT_REPO,
    out: "",
    from: "",
    tags: [],
    assets: DEFAULT_ASSETS,
    assetsDir: "",
  };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    const value = argv[i + 1];
    if (flag === "--version") options.version = value ?? "";
    else if (flag === "--repo") options.repo = value || DEFAULT_REPO;
    else if (flag === "--out") options.out = value ?? "";
    else if (flag === "--from") options.from = value ?? "";
    else if (flag === "--tags") options.tags = (value ?? "").split(",").filter(Boolean);
    else if (flag === "--assets") options.assets = (value ?? "").split(",").filter(Boolean);
    else if (flag === "--assets-dir") options.assetsDir = value ?? "";
    else if (flag.startsWith("-")) throw new Error(`未知参数：${flag}`);
  }
  return options;
}

function main(argv) {
  const options = parseArgs(argv);
  if (!options.version) throw new Error("缺少 --version");

  const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const changelogPath = process.env.RDM_CHANGELOG || join(root, "CHANGELOG.md");
  const changelog = readFileSync(changelogPath, "utf8");

  const version = options.version.trim().replace(/^v/, "");
  const { body, sections } = extractSection(changelog, version);

  // 对比基线：优先显式 --from，其次用真实 tag 过滤 CHANGELOG 小节。
  // 浅克隆或离线时拿不到可信 tag 信息，此时明确告警而不是静默降级。
  let tags = options.tags;
  if (tags.length === 0) {
    const collected = collectTags({ cwd: root, repo: options.repo, sections, version });
    tags = collected.tags;
    if (collected.unresolved) {
      console.warn("警告：无法获取仓库 tag 列表，完整变更链接降级为 commits 链接。");
    }
  }
  const compareBase = resolveCompareBase({ sections, version, tags, from: options.from });

  // 资产列表：优先取构建目录的真实文件名，避免说明里出现不存在的链接。
  const assets = options.assetsDir
    ? assetsFromDir(resolve(options.assetsDir))
    : options.assets;

  const notes = buildNotes({ version, repo: options.repo, body, compareBase, assets });

  if (options.out) {
    const outPath = resolve(options.out);
    mkdirSync(dirname(outPath), { recursive: true });
    writeFileSync(outPath, notes, "utf8");
    console.log(`Release notes for v${version} written to ${outPath}`);
  } else {
    process.stdout.write(notes);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  }
}
