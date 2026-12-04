// 清单守卫：把 README「安全说明」里关于权限的可验证主张落成断言。
// 只读 manifest.json + 检查文件是否存在，不依赖任何 chrome.* API。
//
// 覆盖的 README 句子：
//   - 「host_permissions 仅限 http://127.0.0.1:43721/（与桌面端通信）。」
//   - 「扩展只请求必要的权限：downloads、storage、contextMenus、notifications、
//      activeTab + scripting、webRequest。」
//   - 「<all_urls> 列为 optional（可选）权限，仅当用户在弹窗里开启「网络嗅探」时才运行时申请。」
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const EXT_ROOT = fileURLToPath(new URL("../../", import.meta.url));
const manifest = JSON.parse(readFileSync(path.join(EXT_ROOT, "manifest.json"), "utf8"));

// README「安全说明」逐项列出的权限。清单不得请求清单之外的权限。
const ALLOWED_PERMISSIONS = [
  "downloads",
  "storage",
  "contextMenus",
  "notifications",
  "activeTab",
  "scripting",
  "webRequest",
];

// README：host_permissions 仅限这一个地址。
const EXPECTED_HOST_PERMISSIONS = ["http://127.0.0.1:43721/"];

// <all_urls> 只允许出现在这些可选权限字段里。
const OPTIONAL_PERMISSION_FIELDS = ["optional_permissions", "optional_host_permissions"];

test("manifest is MV3 (README: Manifest V3 浏览器扩展)", () => {
  assert.equal(manifest.manifest_version, 3);
});

test("host_permissions 恰好等于 [\"http://127.0.0.1:43721/\"]", () => {
  // README：「host_permissions 仅限 http://127.0.0.1:43721/（与桌面端通信）。」
  // 用 deepEqual 而不是「包含」——多一个主机权限就等于扩展能访问别的站点。
  assert.deepEqual(manifest.host_permissions, EXPECTED_HOST_PERMISSIONS);
});

test("permissions 是允许清单的子集", () => {
  // README：「扩展只请求必要的权限：downloads / storage / contextMenus /
  // notifications / activeTab + scripting / webRequest。」
  const permissions = manifest.permissions ?? [];
  assert.ok(Array.isArray(permissions), "permissions 应为数组");
  const unexpected = permissions.filter((p) => !ALLOWED_PERMISSIONS.includes(p));
  assert.deepEqual(
    unexpected,
    [],
    `manifest.permissions 含有允许清单之外的权限：${unexpected.join(", ")}`,
  );
});

test("<all_urls> 不在 host_permissions 里", () => {
  const hosts = manifest.host_permissions ?? [];
  assert.ok(
    !hosts.some((pattern) => typeof pattern === "string" && pattern.includes("<all_urls>")),
    `host_permissions 含有 <all_urls>：${JSON.stringify(hosts)}`,
  );
});

test("<all_urls> 不在任何 content_scripts[].matches 里", () => {
  // README：「仅在点击时临时针对当前 Tab 采集，不常驻抓包」，因此不应有常驻的
  // <all_urls> 内容脚本。当前清单没有 content_scripts，这条断言是空过（vacuous），
  // 留着是为了以后有人加静态内容脚本时立刻被拦住。
  const offenders = [];
  (manifest.content_scripts ?? []).forEach((script, i) => {
    (script.matches ?? []).forEach((pattern) => {
      if (typeof pattern === "string" && pattern.includes("<all_urls>")) {
        offenders.push(`content_scripts[${i}].matches: ${pattern}`);
      }
    });
  });
  assert.deepEqual(offenders, [], `<all_urls> 出现在静态内容脚本里：${offenders.join("; ")}`);
});

/** 深度遍历，收集所有含 `<all_urls>` 的字符串及其在清单里的路径。 */
function findAllUrls(node, trail = [], found = []) {
  if (typeof node === "string") {
    if (node.includes("<all_urls>")) found.push({ path: trail.join("."), value: node });
    return found;
  }
  if (Array.isArray(node)) {
    node.forEach((value, i) => findAllUrls(value, [...trail, `[${i}]`], found));
    return found;
  }
  if (node && typeof node === "object") {
    for (const [key, value] of Object.entries(node)) findAllUrls(value, [...trail, key], found);
  }
  return found;
}

test("<all_urls> 在清单里只出现在可选权限字段", () => {
  // README：「<all_urls> 列为 optional（可选）权限，仅当用户在弹窗里开启
  // 「网络嗅探」时才运行时申请；未授权时……扩展不会被动读取任意网站内容。」
  const occurrences = findAllUrls(manifest);
  const misplaced = occurrences.filter(
    (occurrence) => !OPTIONAL_PERMISSION_FIELDS.includes(occurrence.path.split(".")[0]),
  );
  assert.deepEqual(
    misplaced.map((occurrence) => `${occurrence.path} = ${occurrence.value}`),
    [],
    "<all_urls> 出现在可选权限字段之外",
  );
  // 同一句话还声称它「列为 optional」——所以必须至少出现一次，且确实在可选字段里。
  assert.ok(occurrences.length > 0, "清单里应把 <all_urls> 列为可选权限");
});

test("<all_urls> 位于 optional_host_permissions 且不在 permissions 里", () => {
  assert.ok(
    (manifest.optional_host_permissions ?? []).includes("<all_urls>"),
    "optional_host_permissions 应包含 <all_urls>",
  );
  assert.ok(
    !(manifest.permissions ?? []).includes("<all_urls>"),
    "permissions 不应包含 <all_urls>",
  );
});

/** 收集清单里引用的所有本地文件路径 -> 引用位置。 */
function referencedFiles(m) {
  const refs = new Map();
  const add = (rel, where) => {
    if (typeof rel !== "string" || rel.length === 0) return;
    const places = refs.get(rel) ?? [];
    places.push(where);
    refs.set(rel, places);
  };

  add(m.background?.service_worker, "background.service_worker");
  for (const [size, rel] of Object.entries(m.icons ?? {})) add(rel, `icons.${size}`);
  for (const [size, rel] of Object.entries(m.action?.default_icon ?? {})) {
    add(rel, `action.default_icon.${size}`);
  }
  add(m.action?.default_popup, "action.default_popup");
  add(m.options_ui?.page, "options_ui.page");
  (m.content_scripts ?? []).forEach((script, i) => {
    (script.js ?? []).forEach((rel, j) => add(rel, `content_scripts[${i}].js[${j}]`));
    (script.css ?? []).forEach((rel, j) => add(rel, `content_scripts[${i}].css[${j}]`));
  });
  return refs;
}

function isFile(rel) {
  try {
    return statSync(path.join(EXT_ROOT, rel)).isFile();
  } catch {
    return false;
  }
}

test("清单引用的文件（service_worker / content_scripts / icons / 页面）都真实存在", () => {
  const refs = referencedFiles(manifest);

  // 防空过：至少要有 service worker 和三个图标。
  assert.ok(refs.has("src/background.js"), "应收集到 background.service_worker");
  for (const size of ["16", "48", "128"]) {
    assert.ok(
      [...refs.keys()].some((rel) => rel === `icons/icon${size}.png`),
      `应收集到 icons.${size}`,
    );
  }

  const missing = [];
  for (const [rel, places] of refs) {
    if (!isFile(rel)) missing.push(`${rel}（${places.join(", ")}）`);
  }
  assert.deepEqual(missing, [], `清单引用了不存在的文件：${missing.join("; ")}`);
});
