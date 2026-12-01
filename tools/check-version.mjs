import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { extractSection } from "./release-notes.mjs";

const root = dirname(dirname(fileURLToPath(import.meta.url)));

function tomlVersion(path, section) {
  const source = readFileSync(join(root, path), "utf8");
  const sectionPattern = section.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(
    `\\[${sectionPattern}\\][\\s\\S]*?^version\\s*=\\s*"([^"]+)"`,
    "m",
  ).exec(source);
  assert.ok(match, `No version found in [${section}] of ${path}`);
  return match[1];
}

const versions = new Map([
  ["Cargo.toml [workspace.package]", tomlVersion("Cargo.toml", "workspace.package")],
  ["apps/rdm-desktop/Cargo.toml [package]", tomlVersion("apps/rdm-desktop/Cargo.toml", "package")],
]);

const unique = new Set(versions.values());
if (unique.size !== 1) {
  for (const [source, version] of versions) console.error(`${source}: ${version}`);
  throw new Error("RDM version declarations are inconsistent");
}

const version = unique.values().next().value;

// CHANGELOG 是 Release 说明的唯一来源（见 tools/release-notes.mjs），
// 因此版本号提升时必须同步写入该版本小节，否则发布出的说明会是空的。
const changelog = readFileSync(join(root, "CHANGELOG.md"), "utf8");
assert.doesNotThrow(
  () => extractSection(changelog, version),
  `CHANGELOG.md is missing a non-empty section for ${version}`,
);

if (process.env.GITHUB_REF_TYPE === "tag") {
  assert.equal(
    process.env.GITHUB_REF_NAME,
    `v${version}`,
    `Release tag must match manifest version v${version}`,
  );
}

console.log(`RDM version ${version} is consistent across manifests and CHANGELOG.md.`);
