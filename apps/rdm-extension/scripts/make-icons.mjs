// 生成扩展用的品牌 PNG 图标（暖陶土橙圆角底 + 白色下载箭头与底座，4x4 超采样抗锯齿）。
// 输出 icons/icon{16,48,128}.png。运行：npm run icons
//
// 仅使用 Node 内置 zlib，手写 PNG 编码，便于在没有图像工具链的 CI 上重生成。

import { deflateSync } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const iconsDir = join(here, "..", "icons");
mkdirSync(iconsDir, { recursive: true });

// 品牌陶土橙渐变，与桌面端 icons::draw_brand_logo / theme::build_brand_icon_rgba 对齐。
const BG_TOP = [227, 134, 103];
const BG_BOT = [204, 104, 72];
const FG = [255, 255, 255];

const SIZES = [16, 48, 128];

function distToSegment(px, py, ax, ay, bx, by) {
  const abx = bx - ax;
  const aby = by - ay;
  const lenSq = abx * abx + aby * aby;
  if (lenSq <= 1e-8) return Math.hypot(px - ax, py - ay);
  const t = Math.max(0, Math.min(1, ((px - ax) * abx + (py - ay) * aby) / lenSq));
  return Math.hypot(px - (ax + abx * t), py - (ay + aby * t));
}

export function renderBrandRgba(size) {
  const buf = Buffer.alloc(size * size * 4);
  const half = size * 0.5;
  const cornerR = size * 0.25;
  const innerBox = half - cornerR;
  // 小尺寸略加粗线条以保持 16px 下清晰锐利
  const strokeR = size <= 20 ? 0.105 : 0.088;

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let rAcc = 0;
      let gAcc = 0;
      let bAcc = 0;
      let aAcc = 0;

      for (let sy = 0; sy < 4; sy++) {
        for (let sx = 0; sx < 4; sx++) {
          const fx = x + (sx + 0.5) * 0.25;
          const fy = y + (sy + 0.5) * 0.25;
          const dx = Math.abs(fx - half) - innerBox;
          const dy = Math.abs(fy - half) - innerBox;
          const dist = Math.hypot(Math.max(dx, 0), Math.max(dy, 0));
          if (dist <= cornerR) {
            const nx = (fx - half) / half;
            const ny = (fy - half) / half;

            const dStem = distToSegment(nx, ny, 0.0, -0.44, 0.0, 0.24);
            const dLeft = distToSegment(nx, ny, -0.3, -0.04, 0.0, 0.24);
            const dRight = distToSegment(nx, ny, 0.3, -0.04, 0.0, 0.24);
            const dTray = distToSegment(nx, ny, -0.4, 0.48, 0.4, 0.48);

            let col;
            if (Math.min(dStem, dLeft, dRight, dTray) <= strokeR) {
              col = FG;
            } else {
              const ty = Math.max(0, Math.min(1, fy / size));
              const c = [
                BG_TOP[0] + (BG_BOT[0] - BG_TOP[0]) * ty,
                BG_TOP[1] + (BG_BOT[1] - BG_TOP[1]) * ty,
                BG_TOP[2] + (BG_BOT[2] - BG_TOP[2]) * ty,
              ];
              const edgeDist =
                dx > 0 && dy > 0
                  ? cornerR - dist
                  : Math.min(half - Math.abs(fx - half), half - Math.abs(fy - half));
              if (edgeDist <= Math.max(0.9, size * 0.025)) {
                c[0] *= 0.93;
                c[1] *= 0.93;
                c[2] *= 0.93;
              }
              col = c;
            }
            rAcc += col[0];
            gAcc += col[1];
            bAcc += col[2];
            aAcc += 255;
          }
        }
      }

      const i = (y * size + x) * 4;
      if (aAcc > 0) {
        const samples = aAcc / 255;
        buf[i] = Math.round(rAcc / samples);
        buf[i + 1] = Math.round(gAcc / samples);
        buf[i + 2] = Math.round(bAcc / samples);
        buf[i + 3] = Math.round(aAcc / 16);
      }
    }
  }
  return buf;
}

// 编码一个 RGBA 缓冲区为 PNG（8 位 truecolor + alpha）。
export function encodePng(rgba, size) {
  const stride = size * 4;
  const raw = Buffer.alloc((stride + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (stride + 1)] = 0;
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, y * stride + stride);
  }
  const idat = deflateSync(raw);

  const chunks = [];
  chunks.push(signature());
  chunks.push(chunk("IHDR", ihdr(size)));
  chunks.push(chunk("IDAT", idat));
  chunks.push(chunk("IEND", Buffer.alloc(0)));
  return Buffer.concat(chunks);
}

function signature() {
  return Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
}

function ihdr(size) {
  const b = Buffer.alloc(13);
  b.writeUInt32BE(size, 0);
  b.writeUInt32BE(size, 4);
  b[8] = 8;
  b[9] = 6;
  b[10] = 0;
  b[11] = 0;
  b[12] = 0;
  return b;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crc]);
}

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

for (const size of SIZES) {
  const rgba = renderBrandRgba(size);
  const png = encodePng(rgba, size);
  const out = join(iconsDir, `icon${size}.png`);
  writeFileSync(out, png);
  console.log(`wrote ${out} (${png.length} bytes)`);
}
