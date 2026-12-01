import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import {
  DEFAULT_ASSETS,
  assetsFromDir,
  buildNotes,
  collectTags,
  extractSection,
  parseSections,
  resolveCompareBase,
  tagsFromGit,
} from "./release-notes.mjs";

const CHANGELOG = `# Changelog

本项目的重要变更记录在此文件中。

## 0.3.2（2026-12-01）

- 删除任务默认保留文件。
- 修复排队任务仍然启动。

## 0.3.1（2026-11-30）

### 新增

- 双产物发布。
`;

test("parseSections 按顺序解析带日期的版本小节", () => {
  const sections = parseSections(CHANGELOG);
  assert.deepEqual(
    sections.map((section) => section.version),
    ["0.3.2", "0.3.1"],
  );
  assert.match(sections[0].body, /删除任务默认保留文件/);
  assert.doesNotMatch(sections[0].body, /双产物发布/);
});

test("extractSection 容忍 v 前缀并返回相邻小节信息", () => {
  const { body, sections } = extractSection(CHANGELOG, "v0.3.2");
  assert.match(body, /修复排队任务仍然启动/);
  assert.equal(sections[1].version, "0.3.1");
});

test("extractSection 在版本缺失或小节为空时报错", () => {
  assert.throws(() => extractSection(CHANGELOG, "9.9.9"), /找不到版本 9\.9\.9/);
  assert.throws(
    () => extractSection("# Changelog\n\n## 1.0.0（2026-01-01）\n\n## 0.9.0\n\n- x\n", "1.0.0"),
    /小节为空/,
  );
});

test("resolveCompareBase 跳过从未打 tag 的 CHANGELOG 小节", () => {
  const changelog = `# Changelog

## 4.0.0（2026-01-03）

- 四

## 3.5.0（2026-01-02）

- 三点五

## 3.0.0（2026-01-01）

- 三
`;
  const { sections } = extractSection(changelog, "4.0.0");
  // 0.3.x 的实际情况：3.5.0 只有 CHANGELOG 小节、没有 tag，必须回退到 3.0.0。
  assert.equal(resolveCompareBase({ sections, version: "4.0.0", tags: ["v3.0.0", "v4.0.0"] }), "3.0.0");
  // 没有 tag 信息时退回最近小节（用于离线预览）。
  assert.equal(resolveCompareBase({ sections, version: "4.0.0" }), "3.5.0");
  // 显式 --from 优先，且容忍 v 前缀。
  assert.equal(
    resolveCompareBase({ sections, version: "4.0.0", tags: ["v3.0.0"], from: "v3.0.0" }),
    "3.0.0",
  );
  // 最早版本没有更早小节时返回 null。
  assert.equal(resolveCompareBase({ sections, version: "3.0.0", tags: ["v3.0.0"] }), null);
});

test("buildNotes 引用 CHANGELOG 正文并列出全部产物链接", () => {
  const { body } = extractSection(CHANGELOG, "0.3.2");
  const notes = buildNotes({ version: "0.3.2", repo: "owner/repo", body, compareBase: "0.3.1" });

  assert.match(notes, /^## RDM v0\.3\.2/);
  assert.match(notes, /删除任务默认保留文件/);
  for (const name of [
    "rdm-v0.3.2-windows-x64-setup.exe",
    "rdm-v0.3.2-windows-x64-portable.zip",
    "SHA256SUMS.txt",
  ]) {
    assert.ok(
      notes.includes(`https://github.com/owner/repo/releases/download/v0.3.2/${name}`),
      `缺少产物链接 ${name}`,
    );
  }
  assert.ok(notes.includes("https://github.com/owner/repo/compare/v0.3.1...v0.3.2"));
});

test("buildNotes 支持覆盖真实资产列表（0.3.0 只有单个 exe）", () => {
  const notes = buildNotes({
    version: "0.3.0",
    repo: "owner/repo",
    body: "- 三",
    assets: ["rdm-desktop.exe", "SHA256SUMS.txt"],
  });
  assert.ok(notes.includes("rdm-desktop.exe"));
  assert.doesNotMatch(notes, /windows-x64-setup\.exe/);
  assert.ok(notes.includes("https://github.com/owner/repo/commits/v0.3.0"));
});

test("buildNotes 在缺少对比基线时回退到 commits 链接", () => {
  const notes = buildNotes({ version: "0.1.0", repo: "owner/repo", body: "- 首个版本" });
  assert.ok(notes.includes("https://github.com/owner/repo/commits/v0.1.0"));
  assert.doesNotMatch(notes, /compare\//);
});

test("默认资产模板与版本号拼接后不含未替换占位符", () => {
  const names = DEFAULT_ASSETS.map((asset) => asset.replaceAll("{version}", "1.2.3"));
  assert.ok(names.includes("rdm-v1.2.3-windows-x64-setup.exe"));
  assert.ok(names.every((name) => !name.includes("{")));
});

test("生成的说明不包含被 PowerShell 破坏的裸回车", () => {
  const { body } = extractSection(CHANGELOG, "0.3.2");
  const notes = buildNotes({ version: "0.3.2", body, compareBase: "0.3.1" });
  assert.doesNotMatch(notes, /\r/);
  assert.ok(notes.includes("rdm-v0.3.2-windows-x64-setup.exe"));
});

test("assetsFromDir 只收录顶层发布文件，并让 SHA256SUMS 排在最后", () => {
  const dir = mkdtempSync(join(tmpdir(), "rdm-assets-"));
  try {
    writeFileSync(join(dir, "rdm-v0.3.2-windows-x64-portable.zip"), "x");
    writeFileSync(join(dir, "rdm-v0.3.2-windows-x64-setup.exe"), "x");
    writeFileSync(join(dir, "SHA256SUMS.txt"), "x");
    writeFileSync(join(dir, "notes.md"), "x");
    mkdirSync(join(dir, "stage"));
    writeFileSync(join(dir, "stage", "nested.exe"), "x");

    const assets = assetsFromDir(dir);
    assert.deepEqual(assets, [
      "rdm-v0.3.2-windows-x64-portable.zip",
      "rdm-v0.3.2-windows-x64-setup.exe",
      "SHA256SUMS.txt",
    ]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("assetsFromDir 在没有任何产物时报错", () => {
  const dir = mkdtempSync(join(tmpdir(), "rdm-empty-"));
  try {
    assert.throws(() => assetsFromDir(dir), /没有可用于发布的产物/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("tagsFromGit 在非 git 目录下返回空数组而不抛错", () => {
  const dir = mkdtempSync(join(tmpdir(), "rdm-nogit-"));
  try {
    assert.deepEqual(tagsFromGit(dir), []);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectTags 在本地已含更早版本时不再联网", () => {
  const dir = mkdtempSync(join(tmpdir(), "rdm-collect-"));
  try {
    execFileSync("git", ["init", "-q"], { cwd: dir });
    execFileSync("git", ["config", "user.email", "t@t"], { cwd: dir });
    execFileSync("git", ["config", "user.name", "t"], { cwd: dir });
    execFileSync("git", ["commit", "-q", "--allow-empty", "-m", "x"], { cwd: dir });
    execFileSync("git", ["tag", "v1.0.0"], { cwd: dir });
    execFileSync("git", ["tag", "v2.0.0"], { cwd: dir });

    const sections = [{ version: "2.0.0" }, { version: "1.0.0" }];
    const collected = collectTags({ cwd: dir, sections, version: "2.0.0", repo: "invalid/repo" });
    assert.equal(collected.unresolved, false);
    assert.ok(collected.tags.includes("v1.0.0"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("collectTags 在浅克隆且无网络时标记 unresolved，而不是静默降级", () => {
  const dir = mkdtempSync(join(tmpdir(), "rdm-shallow-"));
  try {
    execFileSync("git", ["init", "-q"], { cwd: dir });
    execFileSync("git", ["config", "user.email", "t@t"], { cwd: dir });
    execFileSync("git", ["config", "user.name", "t"], { cwd: dir });
    execFileSync("git", ["commit", "-q", "--allow-empty", "-m", "x"], { cwd: dir });
    // 只有当前 tag，缺少更早版本 —— 正是 CI 浅克隆的行为。
    execFileSync("git", ["tag", "v2.0.0"], { cwd: dir });

    const sections = [{ version: "2.0.0" }, { version: "1.0.0" }];
    const collected = collectTags({
      cwd: dir,
      sections,
      version: "2.0.0",
      repo: "invalid/repo/does-not-exist",
    });
    assert.equal(collected.unresolved, true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
