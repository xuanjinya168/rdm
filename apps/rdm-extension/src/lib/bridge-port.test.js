// 桥端口单一真相：README「工作原理 / 安全说明」里关于桥地址的可验证主张。
// 跨语言：读扩展 config.js 的导出值，并解析 Rust 源码取 BRIDGE_PORT 常量。
// 不依赖任何 chrome.* API。
//
// 覆盖的 README 句子：
//   - 「桥固定端口 43721，与 crates/rdm-bridge/src/lib.rs 中的 BRIDGE_PORT 一致。v1 不做可配置端口。」
//   - 「桌面端启动时用 axum 起这个桥，绑定 127.0.0.1:43721。」
//   - 「桥仅绑定到 127.0.0.1，不对外网或局域网开放。」
//   - 「扩展与桌面端之间通过一个仅监听 127.0.0.1 的本地 HTTP 桥通信。」
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

import {
  BRIDGE_HOST,
  BRIDGE_PORT,
  BRIDGE_BASE_URL,
  HEALTH_URL,
  DOWNLOADS_URL,
  MEDIA_CANDIDATES_URL,
} from "./config.js";

const EXT_ROOT = fileURLToPath(new URL("../../", import.meta.url));
const REPO_ROOT = fileURLToPath(new URL("../../../../", import.meta.url));
const RUST_BRIDGE_REL = "crates/rdm-bridge/src/lib.rs";
const RUST_BRIDGE = path.join(REPO_ROOT, ...RUST_BRIDGE_REL.split("/"));

// 桥端口钉死 43721：两端同时改成别的端口时，这条断言会失败，不会悄悄漂移。
const CANONICAL_PORT = 43721;

const rustRaw = readFileSync(RUST_BRIDGE, "utf8");

/** 去掉 Rust 的行注释与块注释，避免匹配到被注释掉的常量。 */
function stripRustComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
}

const rustSource = stripRustComments(rustRaw);

/** 从 Rust 源码里取所有 `const BRIDGE_PORT: u16 = <数字>;` 的数值。 */
function parseRustBridgePorts(source) {
  const re = /(?:pub\s+)?const\s+BRIDGE_PORT\s*:\s*u16\s*=\s*([0-9][0-9_]*)\s*;/g;
  const ports = [];
  let match;
  while ((match = re.exec(source)) !== null) {
    ports.push(Number(match[1].replace(/_/g, "")));
  }
  return ports;
}

test("桥的 Rust 源文件存在且就是本测试解析的文件", () => {
  assert.ok(existsSync(RUST_BRIDGE), `找不到 ${RUST_BRIDGE_REL}`);
});

test("Rust 侧 BRIDGE_PORT 与扩展 config.js 的 BRIDGE_PORT 一致", () => {
  const ports = parseRustBridgePorts(rustSource);
  assert.ok(ports.length > 0, `${RUST_BRIDGE_REL} 里没有解析到 const BRIDGE_PORT: u16 = …;`);
  for (const port of ports) {
    assert.equal(port, BRIDGE_PORT, `Rust 侧 BRIDGE_PORT=${port}，扩展 config.js=${BRIDGE_PORT}`);
  }
});

test("桥端口钉死为 43721（v1 不做可配置端口）", () => {
  assert.equal(BRIDGE_PORT, CANONICAL_PORT);
  for (const port of parseRustBridgePorts(rustSource)) {
    assert.equal(port, CANONICAL_PORT);
  }
});

test("Rust 侧桥只绑定回环地址 127.0.0.1", () => {
  // README：「桌面端启动时用 axum 起这个桥，绑定 127.0.0.1:43721」/
  // 「桥仅绑定到 127.0.0.1，不对外网或局域网开放。」
  // 若将来把 bind 表达式改成别的写法（例如 Ipv4Addr::LOCALHOST），这条守卫需要同步更新。
  assert.match(
    rustSource,
    /SocketAddr::from\(\(\[\s*127\s*,\s*0\s*,\s*0\s*,\s*1\s*\]\s*,\s*BRIDGE_PORT\s*\)\)/,
    `${RUST_BRIDGE_REL} 里没有找到绑定到 [127, 0, 0, 1] + BRIDGE_PORT 的监听地址`,
  );
  assert.doesNotMatch(
    rustSource,
    /\[\s*0\s*,\s*0\s*,\s*0\s*,\s*0\s*\]/,
    `${RUST_BRIDGE_REL} 里出现了绑定到 0.0.0.0 的地址`,
  );
});

test("config.js 的桥地址只指向 127.0.0.1", () => {
  assert.equal(BRIDGE_HOST, "127.0.0.1");
  const urls = { BRIDGE_BASE_URL, HEALTH_URL, DOWNLOADS_URL, MEDIA_CANDIDATES_URL };
  for (const [name, value] of Object.entries(urls)) {
    const parsed = new URL(value);
    assert.equal(parsed.protocol, "http:", name);
    assert.equal(parsed.hostname, "127.0.0.1", name);
    assert.equal(parsed.port, String(BRIDGE_PORT), name);
  }
});

test("manifest host_permissions 与 config.js 派生的桥地址一致", () => {
  const manifest = JSON.parse(readFileSync(path.join(EXT_ROOT, "manifest.json"), "utf8"));
  assert.deepEqual(manifest.host_permissions, [`http://${BRIDGE_HOST}:${BRIDGE_PORT}/`]);
});

function walkFiles(dir) {
  const files = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...walkFiles(full));
    else if (entry.isFile()) files.push(full);
  }
  return files;
}

// 硬编码的「地址形式」才算违规；popup.html 里「仅监听 127.0.0.1」这类纯展示文案不算。
const HARDCODED_BRIDGE_ADDRESS =
  /\b43721\b|https?:\/\/127\.0\.0\.1|127\.0\.0\.1\s*:\s*\d+|localhost\s*:\s*\d+/i;

test("桥地址在扩展源码里只定义于 config.js", () => {
  // 「单一真相」：除了 config.js，其他源码都应从它 import，而不是各写一份地址。
  // manifest.json 必须自己声明主机权限，所以不在扫描范围内。
  const offenders = [];
  for (const file of walkFiles(path.join(EXT_ROOT, "src"))) {
    const rel = path.relative(EXT_ROOT, file).split(path.sep).join("/");
    if (rel === "src/lib/config.js" || rel.endsWith(".test.js")) continue;
    const text = readFileSync(file, "utf8");
    const match = HARDCODED_BRIDGE_ADDRESS.exec(text);
    if (match) offenders.push(`${rel}（${match[0]}）`);
  }
  assert.deepEqual(
    offenders,
    [],
    `这些文件硬编码了桥地址，应改为从 src/lib/config.js 引入：${offenders.join(", ")}`,
  );
});
