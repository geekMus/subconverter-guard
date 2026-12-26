// Minimal zero-dependency QR Code Model 2 (Byte mode, ECC level M, versions 1–16)
// encoder that emits a compact single SVG <path> string for crisp rendering.

interface VersionSpec {
  version: number;
  totalCodewords: number;
  ecCodewordsPerBlock: number;
  blocks: Array<{ count: number; dataCodewords: number }>;
  alignmentCenters: number[];
}

// ISO/IEC 18004 Table 7 & Table 9 for Error Correction Level M (versions 1–16)
const VERSION_SPECS: VersionSpec[] = [
  { version: 1, totalCodewords: 26, ecCodewordsPerBlock: 10, blocks: [{ count: 1, dataCodewords: 16 }], alignmentCenters: [] },
  { version: 2, totalCodewords: 44, ecCodewordsPerBlock: 16, blocks: [{ count: 1, dataCodewords: 28 }], alignmentCenters: [6, 18] },
  { version: 3, totalCodewords: 70, ecCodewordsPerBlock: 26, blocks: [{ count: 1, dataCodewords: 44 }], alignmentCenters: [6, 22] },
  { version: 4, totalCodewords: 100, ecCodewordsPerBlock: 18, blocks: [{ count: 2, dataCodewords: 32 }], alignmentCenters: [6, 26] },
  { version: 5, totalCodewords: 134, ecCodewordsPerBlock: 24, blocks: [{ count: 2, dataCodewords: 43 }], alignmentCenters: [6, 30] },
  { version: 6, totalCodewords: 172, ecCodewordsPerBlock: 16, blocks: [{ count: 4, dataCodewords: 27 }], alignmentCenters: [6, 34] },
  { version: 7, totalCodewords: 196, ecCodewordsPerBlock: 18, blocks: [{ count: 4, dataCodewords: 31 }], alignmentCenters: [6, 22, 38] },
  { version: 8, totalCodewords: 242, ecCodewordsPerBlock: 22, blocks: [{ count: 2, dataCodewords: 38 }, { count: 2, dataCodewords: 39 }], alignmentCenters: [6, 24, 42] },
  { version: 9, totalCodewords: 292, ecCodewordsPerBlock: 22, blocks: [{ count: 3, dataCodewords: 36 }, { count: 2, dataCodewords: 37 }], alignmentCenters: [6, 26, 46] },
  { version: 10, totalCodewords: 346, ecCodewordsPerBlock: 26, blocks: [{ count: 4, dataCodewords: 43 }, { count: 1, dataCodewords: 44 }], alignmentCenters: [6, 28, 50] },
  { version: 11, totalCodewords: 404, ecCodewordsPerBlock: 30, blocks: [{ count: 1, dataCodewords: 50 }, { count: 4, dataCodewords: 51 }], alignmentCenters: [6, 30, 54] },
  { version: 12, totalCodewords: 466, ecCodewordsPerBlock: 22, blocks: [{ count: 6, dataCodewords: 36 }, { count: 2, dataCodewords: 37 }], alignmentCenters: [6, 32, 58] },
  { version: 13, totalCodewords: 532, ecCodewordsPerBlock: 22, blocks: [{ count: 8, dataCodewords: 37 }, { count: 1, dataCodewords: 38 }], alignmentCenters: [6, 34, 62] },
  { version: 14, totalCodewords: 581, ecCodewordsPerBlock: 24, blocks: [{ count: 4, dataCodewords: 40 }, { count: 5, dataCodewords: 41 }], alignmentCenters: [6, 26, 46, 66] },
  { version: 15, totalCodewords: 655, ecCodewordsPerBlock: 24, blocks: [{ count: 5, dataCodewords: 41 }, { count: 5, dataCodewords: 42 }], alignmentCenters: [6, 26, 48, 70] },
  { version: 16, totalCodewords: 733, ecCodewordsPerBlock: 28, blocks: [{ count: 7, dataCodewords: 45 }, { count: 3, dataCodewords: 46 }], alignmentCenters: [6, 26, 50, 74] },
];

// GF(256) with primitive polynomial 0x11d
const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) GF_EXP[i] = GF_EXP[i - 255]!;
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a]! + GF_LOG[b]!]!;
}

function rsGeneratorPoly(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i]!;
    for (let j = 0; j < poly.length; j++) {
      next[j] = next[j]! ^ poly[j]!;
      next[j + 1] = next[j + 1]! ^ gfMul(poly[j]!, factor);
    }
    poly = next;
  }
  return poly;
}

function rsComputeEc(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGeneratorPoly(ecCount);
  const res = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i]! ^ res[0]!;
    res.copyWithin(0, 1);
    res[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j++) {
        res[j] = res[j]! ^ gfMul(gen[j + 1]!, factor);
      }
    }
  }
  return res;
}

function totalDataCapacity(spec: VersionSpec): number {
  return spec.blocks.reduce((sum, b) => sum + b.count * b.dataCodewords, 0);
}

function selectVersion(byteLen: number): VersionSpec | null {
  for (const spec of VERSION_SPECS) {
    const lenBits = spec.version <= 9 ? 8 : 16;
    const capBytes = totalDataCapacity(spec);
    const headerBits = 4 + lenBits;
    if (headerBits + byteLen * 8 <= capBytes * 8) {
      return spec;
    }
  }
  return null;
}

function encodeDataCodewords(bytes: Uint8Array, spec: VersionSpec): Uint8Array {
  const capBytes = totalDataCapacity(spec);
  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i--) bits.push((val >>> i) & 1);
  };

  // Byte mode indicator: 0100
  pushBits(0b0100, 4);
  pushBits(bytes.length, spec.version <= 9 ? 8 : 16);
  for (let i = 0; i < bytes.length; i++) pushBits(bytes[i]!, 8);

  // Terminator (up to 4 zero bits)
  const remaining = capBytes * 8 - bits.length;
  pushBits(0, Math.min(4, Math.max(0, remaining)));
  while (bits.length % 8 !== 0) bits.push(0);

  const codewords = new Uint8Array(capBytes);
  let pos = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let b = 0;
    for (let j = 0; j < 8; j++) b = (b << 1) | bits[i + j]!;
    codewords[pos++] = b;
  }
  let padIdx = 0;
  while (pos < capBytes) {
    codewords[pos++] = padIdx % 2 === 0 ? 0xec : 0x11;
    padIdx++;
  }
  return codewords;
}

function interleaveCodewords(data: Uint8Array, spec: VersionSpec): Uint8Array {
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  for (const group of spec.blocks) {
    for (let i = 0; i < group.count; i++) {
      const slice = data.subarray(offset, offset + group.dataCodewords);
      offset += group.dataCodewords;
      dataBlocks.push(slice);
      ecBlocks.push(rsComputeEc(slice, spec.ecCodewordsPerBlock));
    }
  }
  const out = new Uint8Array(spec.totalCodewords);
  let idx = 0;
  const maxDataLen = Math.max(...dataBlocks.map((b) => b.length));
  for (let i = 0; i < maxDataLen; i++) {
    for (const block of dataBlocks) {
      if (i < block.length) out[idx++] = block[i]!;
    }
  }
  for (let i = 0; i < spec.ecCodewordsPerBlock; i++) {
    for (const block of ecBlocks) {
      out[idx++] = block[i]!;
    }
  }
  return out;
}

function bchFormatInfo(mask: number): number {
  // ECC level M = 00
  const data = (0b00 << 3) | mask;
  let rem = data << 10;
  const gen = 0b10100110111;
  for (let i = 14; i >= 10; i--) {
    if ((rem >>> i) & 1) rem ^= gen << (i - 10);
  }
  return ((data << 10) | rem) ^ 0x5412;
}

function bchVersionInfo(version: number): number {
  let rem = version << 12;
  const gen = 0b1111100100101;
  for (let i = 17; i >= 12; i--) {
    if ((rem >>> i) & 1) rem ^= gen << (i - 12);
  }
  return (version << 12) | rem;
}

function buildBaseMatrix(spec: VersionSpec): { size: number; modules: Int8Array; reserved: Uint8Array } {
  const size = 17 + spec.version * 4;
  const modules = new Int8Array(size * size);
  const reserved = new Uint8Array(size * size);

  const setFixed = (x: number, y: number, dark: boolean) => {
    const i = y * size + x;
    modules[i] = dark ? 1 : 0;
    reserved[i] = 1;
  };

  const placeFinder = (ox: number, oy: number) => {
    for (let dy = -1; dy <= 7; dy++) {
      for (let dx = -1; dx <= 7; dx++) {
        const x = ox + dx;
        const y = oy + dy;
        if (x < 0 || x >= size || y < 0 || y >= size) continue;
        const isBorder = dx === -1 || dx === 7 || dy === -1 || dy === 7;
        const isOuter = dx === 0 || dx === 6 || dy === 0 || dy === 6;
        const isInner = dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4;
        setFixed(x, y, !isBorder && (isOuter || isInner));
      }
    }
  };

  placeFinder(0, 0);
  placeFinder(size - 7, 0);
  placeFinder(0, size - 7);

  // Alignment patterns
  const centers = spec.alignmentCenters;
  for (const cy of centers) {
    for (const cx of centers) {
      if (reserved[cy * size + cx]) continue;
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) {
          const dist = Math.max(Math.abs(dx), Math.abs(dy));
          setFixed(cx + dx, cy + dy, dist !== 1);
        }
      }
    }
  }

  // Timing patterns
  for (let i = 8; i < size - 8; i++) {
    if (!reserved[6 * size + i]) setFixed(i, 6, i % 2 === 0);
    if (!reserved[i * size + 6]) setFixed(6, i, i % 2 === 0);
  }

  // Dark module
  setFixed(8, 4 * spec.version + 9, true);

  // Reserve format info cells
  for (let i = 0; i <= 8; i++) {
    if (!reserved[8 * size + i]) setFixed(i, 8, false);
    if (!reserved[i * size + 8]) setFixed(8, i, false);
  }
  for (let i = 0; i < 8; i++) {
    setFixed(size - 1 - i, 8, false);
    if (i < 7) setFixed(8, size - 1 - i, false);
  }

  // Version info (version >= 7)
  if (spec.version >= 7) {
    const bits = bchVersionInfo(spec.version);
    for (let i = 0; i < 18; i++) {
      const dark = ((bits >>> i) & 1) === 1;
      const a = Math.floor(i / 3);
      const b = (i % 3) + size - 11;
      setFixed(a, b, dark);
      setFixed(b, a, dark);
    }
  }

  return { size, modules, reserved };
}

function writeDataBits(size: number, modules: Int8Array, reserved: Uint8Array, codewords: Uint8Array) {
  const totalBits = codewords.length * 8;
  let bitIdx = 0;
  let upward = true;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let step = 0; step < size; step++) {
      const y = upward ? size - 1 - step : step;
      for (let j = 0; j < 2; j++) {
        const x = right - j;
        const idx = y * size + x;
        if (reserved[idx]) continue;
        let dark = false;
        if (bitIdx < totalBits) {
          dark = ((codewords[bitIdx >>> 3]! >>> (7 - (bitIdx & 7))) & 1) === 1;
          bitIdx++;
        }
        modules[idx] = dark ? 1 : 0;
      }
    }
    upward = !upward;
  }
}

function applyMask(size: number, base: Int8Array, reserved: Uint8Array, mask: number): Int8Array {
  const out = new Int8Array(base);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const idx = y * size + x;
      if (reserved[idx]) continue;
      let flip = false;
      switch (mask) {
        case 0: flip = (x + y) % 2 === 0; break;
        case 1: flip = y % 2 === 0; break;
        case 2: flip = x % 3 === 0; break;
        case 3: flip = (x + y) % 3 === 0; break;
        case 4: flip = (Math.floor(y / 2) + Math.floor(x / 3)) % 2 === 0; break;
        case 5: flip = ((x * y) % 2) + ((x * y) % 3) === 0; break;
        case 6: flip = (((x * y) % 2) + ((x * y) % 3)) % 2 === 0; break;
        case 7: flip = (((x + y) % 2) + ((x * y) % 3)) % 2 === 0; break;
      }
      if (flip) out[idx] = out[idx]! ^ 1;
    }
  }
  return out;
}

function writeFormatInfo(size: number, modules: Int8Array, mask: number) {
  const bits = bchFormatInfo(mask);
  // First copy (around top-left)
  for (let i = 0; i <= 5; i++) modules[8 * size + i] = (bits >>> i) & 1;
  modules[8 * size + 7] = (bits >>> 6) & 1;
  modules[8 * size + 8] = (bits >>> 7) & 1;
  modules[7 * size + 8] = (bits >>> 8) & 1;
  for (let i = 9; i < 15; i++) modules[(14 - i) * size + 8] = (bits >>> i) & 1;

  // Second copy (bottom-left and top-right)
  for (let i = 0; i < 8; i++) modules[(size - 1 - i) * size + 8] = (bits >>> i) & 1;
  for (let i = 8; i < 15; i++) modules[8 * size + (size - 15 + i)] = (bits >>> i) & 1;
}

function computePenalty(size: number, modules: Int8Array): number {
  let score = 0;
  // Rule 1: runs of 5+ identical modules
  for (let y = 0; y < size; y++) {
    let run = 1;
    for (let x = 1; x < size; x++) {
      if (modules[y * size + x] === modules[y * size + x - 1]) {
        run++;
      } else {
        if (run >= 5) score += 3 + (run - 5);
        run = 1;
      }
    }
    if (run >= 5) score += 3 + (run - 5);
  }
  for (let x = 0; x < size; x++) {
    let run = 1;
    for (let y = 1; y < size; y++) {
      if (modules[y * size + x] === modules[(y - 1) * size + x]) {
        run++;
      } else {
        if (run >= 5) score += 3 + (run - 5);
        run = 1;
      }
    }
    if (run >= 5) score += 3 + (run - 5);
  }
  // Rule 2: 2x2 blocks
  for (let y = 0; y < size - 1; y++) {
    for (let x = 0; x < size - 1; x++) {
      const c = modules[y * size + x];
      if (
        c === modules[y * size + x + 1] &&
        c === modules[(y + 1) * size + x] &&
        c === modules[(y + 1) * size + x + 1]
      ) {
        score += 3;
      }
    }
  }
  // Rule 4: balance of dark modules
  let dark = 0;
  for (let i = 0; i < modules.length; i++) if (modules[i]) dark++;
  const percent = (dark * 100) / modules.length;
  score += Math.floor(Math.abs(percent - 50) / 5) * 10;
  return score;
}

export interface QrSvgData {
  size: number;
  path: string;
}

export function generateQrSvg(text: string): QrSvgData | null {
  if (!text) return null;
  const bytes = new TextEncoder().encode(text);
  const spec = selectVersion(bytes.length);
  if (!spec) return null;

  const data = encodeDataCodewords(bytes, spec);
  const interleaved = interleaveCodewords(data, spec);
  const { size, modules, reserved } = buildBaseMatrix(spec);
  writeDataBits(size, modules, reserved, interleaved);

  let bestMask = 0;
  let bestScore = Number.MAX_SAFE_INTEGER;
  let bestMatrix: Int8Array | null = null;
  for (let mask = 0; mask < 8; mask++) {
    const candidate = applyMask(size, modules, reserved, mask);
    writeFormatInfo(size, candidate, mask);
    const score = computePenalty(size, candidate);
    if (score < bestScore) {
      bestScore = score;
      bestMask = mask;
      bestMatrix = candidate;
    }
  }
  if (!bestMatrix) return null;
  writeFormatInfo(size, bestMatrix, bestMask);

  const quiet = 2;
  const parts: string[] = [];
  for (let y = 0; y < size; y++) {
    let runStart = -1;
    for (let x = 0; x <= size; x++) {
      const dark = x < size && bestMatrix[y * size + x] === 1;
      if (dark && runStart === -1) {
        runStart = x;
      } else if (!dark && runStart !== -1) {
        parts.push(`M${runStart + quiet},${y + quiet}h${x - runStart}v1h-${x - runStart}z`);
        runStart = -1;
      }
    }
  }
  return { size: size + quiet * 2, path: parts.join("") };
}
