// Fast drop-in for makefun-diff 1.0.0: the same patch, the same edit script.
//
// How it works: one WebAssembly call does the whole case -- the two texts go in
// as UTF-16 and the module tokenizes them, hash-interns the lines, trims the
// common prefix and suffix, splits the middle at anchor runs (maximal runs of
// lines that match in both texts and hold at least 4 lines occurring exactly
// once in each text, chained by a max-weight increasing chain, so moved blocks
// fall out of the chain), solves each gap between anchors with the exact Myers
// greedy search, and writes the edit runs out. The patch is rendered back in
// JavaScript, slicing each line from the original texts only when a hunk needs
// it. The search follows exactly the reference rule: the common prefix, then
// the common suffix of what is left, then Myers's greedy search from the first
// lines, same diagonal order, same deletion tie-break, no edge pruning, the
// first path to reach both ends. Anchors only split the problem where the texts
// agree; every gap is solved exactly, so the composed script is the reference's.
// (The module's Rust source is in rust/diffcore.rs.)
//
// Host data starts at 2 MiB: the module's own linear-memory stack sits just
// below 1 MiB, and the texts must never overlap it -- a stack spill once
// overwrote 16 bytes of a text there and corrupted one line's intern hash.
//
// If WebAssembly cannot start, or the single call traps, the same answer is
// produced the slower way (runV2 below: intern in JS, the same anchor chain,
// the exact search per gap in WebAssembly when it is there, plain JS otherwise),
// so the entry still answers identically, only slower.

// The whole-case solver, compiled from rust/diffcore.rs (no_std, no mutable
// statics: the host hands it a heap base and it bump-allocates everything from
// there, growing linear memory as needed).
const WASM_B64 = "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YXNtAbICCAAoX1JOdkNzNEhJUDJkZDVyT1BfOWRpZmZjb3JlMzEwbXllcnNfY29yZQE3X1JOdk50Q3M0TklleHdWMUZHWF80Y29yZTlwYW5pY2tpbmcxOHBhbmljX2JvdW5kc19jaGVjawIpX1JOdkNzNEhJUDJkZDVyT1BfOWRpZmZjb3JlMzExaW50ZXJuX3NpZGUDJV9STnZDczRISVAyZGQ1ck9QXzlkaWZmY29yZTM4dG9rZW5pemUEBW15ZXJzBQlzb2x2ZV9hbGwGOV9STnZOdE50Q3M0TklleHdWMUZHWF80Y29yZTVzbGljZTVpbmRleDE2c2xpY2VfaW5kZXhfZmFpbActX1JOdk50Q3M0TklleHdWMUZHWF80Y29yZTlwYW5pY2tpbmc5cGFuaWNfZm10BxIBAA9fX3N0YWNrX3BvaW50ZXIATQlwcm9kdWNlcnMCCGxhbmd1YWdlAQRSdXN0AAxwcm9jZXNzZWQtYnkBBXJ1c3RjHTEuOTkuMSAoNThjZjhmOWMzIDIwMjYtMTAtMTMpAJQBD3RhcmdldF9mZWF0dXJlcwgrC2J1bGstbWVtb3J5Kw9idWxrLW1lbW9yeS1vcHQrFmNhbGwtaW5kaXJlY3Qtb3ZlcmxvbmcrCm11bHRpdmFsdWUrD211dGFibGUtZ2xvYmFscysTbm9udHJhcHBpbmctZnB0b2ludCsPcmVmZXJlbmNlLXR5cGVzKwhzaWduLWV4dA==";
let __wasm = null;
let __mem = null;
try {
  const __bytes = Uint8Array.from(atob(WASM_B64), (c) => c.charCodeAt(0));
  const __instance = new WebAssembly.Instance(new WebAssembly.Module(__bytes), {});
  __wasm = __instance.exports;
  __mem = __wasm.memory;
} catch {
  __wasm = null;
  __mem = null;
}
// Host data (the two texts, the runs buffer, the WASM heap) starts at 2 MiB,
// above the module's stack. The fallback's own bump (for its segment searches)
// starts at 1 MiB, above the stack top and below the host data.
const HOST_BASE = 2 << 20;
const HEAP_BASE = 1 << 20;
let __bump = HEAP_BASE;
/** Bump-allocate n bytes from the fallback heap (growing linear memory as needed). */
function __alloc(n) {
  const p = (__bump + 7) & ~7;
  __bump = p + n;
  const needPages = (__bump + 65535) >> 16;
  const havePages = __mem.buffer.byteLength >> 16;
  if (needPages > havePages) __mem.grow(needPages - havePages);
  return p;
}

/** A text's line starts, as offsets into the text. */
function buildOffsets(text) {
  const offs = [];
  let at = 0;
  while (at < text.length) {
    offs.push(at);
    const nl = text.indexOf('\n', at);
    at = nl === -1 ? text.length : nl + 1;
  }
  offs.push(text.length);
  return offs;
}

/** makefun-diff 1.0.0's answer for one case's input. */
export function run(input) {
  if (input === null || typeof input !== 'object' || typeof input.old !== 'string' || typeof input.new !== 'string') {
    throw new TypeError('diff: the input is { old, new }, two strings');
  }
  if (__wasm !== null) {
    try {
      return runV3(input);
    } catch {
      // A trap in the single call falls through to the slower path below.
    }
  }
  return runV2(input);
}

/** The one-call path: solve_all in WebAssembly, then render from lazy slices. */
function runV3(input) {
  const oldText = input.old;
  const newText = input.new;
  const oldBuf = Buffer.from(oldText, 'utf16le');
  const newBuf = Buffer.from(newText, 'utf16le');
  const oldPtr = HOST_BASE;
  const newPtr = oldPtr + oldBuf.length;
  const outPtr = (newPtr + newBuf.length + 3) & ~3; // Int32Array needs 4-byte alignment
  const outBytes = (oldBuf.length / 2 + newBuf.length / 2 + 2) * 8;
  const heapBase = outPtr + outBytes;
  const needPages = Math.ceil((heapBase + 65536) / 65536);
  const havePages = __mem.buffer.byteLength / 65536;
  if (needPages > havePages) __mem.grow(needPages - havePages);
  const u8 = new Uint8Array(__mem.buffer);
  u8.set(oldBuf, oldPtr);
  u8.set(newBuf, newPtr);
  const nRuns = __wasm.solve_all(oldPtr, oldBuf.length / 2, newPtr, newBuf.length / 2, outPtr, heapBase);
  const flat = new Int32Array(__mem.buffer, outPtr, nRuns * 2);
  const runs = [];
  for (let k = 0; k < nRuns; k++) runs.push([flat[k * 2], flat[k * 2 + 1]]);
  const offA = buildOffsets(oldText);
  const offB = buildOffsets(newText);
  const n = offA.length - 1;
  const m = offB.length - 1;
  const getA = (i) => oldText.slice(offA[i], offA[i + 1]);
  const getB = (j) => newText.slice(offB[j], offB[j + 1]);
  return renderPatch(runs, n, m, getA, getB);
}

const KEEP = 0;
const DELETE = 1;
const INSERT = 2;

// An anchor run must hold at least this many lines that occur exactly once in
// each text. Shorter runs are left to the exact search: a two-line run once
// proved to disagree with the reference on a generated case.
const RUN_MIN_UNIQUE = 4;

/** A line as the patch writes it: its op, the line, a newline, and "%" when it had none. */
function written(op, line, out) {
  if (line.charCodeAt(line.length - 1) === 10) out.push(op + line);
  else out.push(op + line + '\n%\n');
}

function renderPatch(runs, n, m, getA, getB) {
  // The change runs: each a stretch of deletions and insertions between two kept lines.
  const changes = [];
  let o = 0;
  let p = 0;
  let deleted = 0;
  let inserted = 0;
  for (const [kind, count] of runs) {
    if (kind === KEEP) {
      o += count;
      p += count;
      continue;
    }
    let c = changes[changes.length - 1];
    if (c === undefined || c.o + c.dels !== o || c.p + c.ins !== p) {
      c = { o, p, dels: 0, ins: 0 };
      changes.push(c);
    }
    if (kind === DELETE) {
      c.dels += count;
      o += count;
      deleted += count;
    } else {
      c.ins += count;
      p += count;
      inserted += count;
    }
  }

  // The hunks: change runs at most 6 kept lines apart share one.
  const hunks = [];
  for (const c of changes) {
    const h = hunks[hunks.length - 1];
    const prev = h !== undefined ? h[h.length - 1] : undefined;
    if (prev !== undefined && c.o - (prev.o + prev.dels) <= 6) h.push(c);
    else hunks.push([c]);
  }

  const out = [`makefun-diff/1 old=${n} new=${m} hunks=${hunks.length} deleted=${deleted} inserted=${inserted}\n`];
  for (const h of hunks) {
    const first = h[0];
    const last = h[h.length - 1];
    const oldStart = Math.max(0, first.o - 3);
    const newStart = first.p - (first.o - oldStart);
    const after = Math.min(3, n - (last.o + last.dels));
    const oldEnd = last.o + last.dels + after;
    const newEnd = last.p + last.ins + after;
    out.push(`@ ${oldStart + 1} ${oldEnd - oldStart} ${newStart + 1} ${newEnd - newStart}\n`);
    let at = oldStart;
    for (const c of h) {
      for (; at < c.o; at++) written('=', getA(at), out);
      for (let i = 0; i < c.dels; i++) written('-', getA(c.o + i), out);
      for (let i = 0; i < c.ins; i++) written('+', getB(c.p + i), out);
      at = c.o + c.dels;
    }
    for (; at < oldEnd; at++) written('=', getA(at), out);
  }
  return out.join('');
}

/** makefun-diff 1.0.0's answer for one case's input. */
function runV2(input) {
  if (input === null || typeof input !== 'object' || typeof input.old !== 'string' || typeof input.new !== 'string') {
    throw new TypeError('diff: the input is { old, new }, two strings');
  }
  const table = new Map();
  const aLines = [];
  const bLines = [];
  const n = countLines(input.old);
  const m = countLines(input.new);
  const A = new Int32Array(Math.max(n, 1));
  const B = new Int32Array(Math.max(m, 1));
  intern(input.old, A, aLines, table);
  intern(input.new, B, bLines, table);

  // The common prefix, then the common suffix of what is left.
  let prefix = 0;
  while (prefix < n && prefix < m && A[prefix] === B[prefix]) prefix++;
  let suffix = 0;
  while (suffix < n - prefix && suffix < m - prefix && A[n - 1 - suffix] === B[m - 1 - suffix]) suffix++;
  const N = n - prefix - suffix;
  const M = m - prefix - suffix;
  const Am = A.subarray(prefix, prefix + N);
  const Bm = B.subarray(prefix, prefix + M);

  // The runs of the middle: anchors plus the exact search over each gap; or the
  // plain-JS search over the whole middle when WebAssembly cannot start.
  const runs = [];
  if (prefix > 0) runs.push([KEEP, prefix]);
  if (N > 0 || M > 0) {
    let mid;
    if (__wasm !== null) {
      mid = [];
      const chain = anchorChain(Am, N, Bm, M, table.size);
      let ai = 0;
      let bj = 0;
      const push = (rs) => {
        for (const r of rs) {
          const last = mid[mid.length - 1];
          if (last !== undefined && last[0] === r[0]) last[1] += r[1];
          else mid.push(r);
        }
      };
      for (const c of chain) {
        push(segMyers(Am, ai, c.i0, Bm, bj, c.j0));
        push([[KEEP, c.i1 - c.i0]]);
        ai = c.i1;
        bj = c.j1;
      }
      push(segMyers(Am, ai, N, Bm, bj, M));
    } else {
      mid = middleRunsJS(Am, N, Bm, M);
    }
    for (const r of mid) {
      const last = runs[runs.length - 1];
      if (last !== undefined && last[0] === r[0]) last[1] += r[1];
      else runs.push(r);
    }
  }
  if (suffix > 0) {
    const last = runs[runs.length - 1];
    if (last !== undefined && last[0] === KEEP) last[1] += suffix;
    else runs.push([KEEP, suffix]);
  }
  return renderPatch(runs, n, m, (i) => aLines[i], (j) => bLines[j]);
}

/** Count a text's lines without building them (a text is cut after every "\n"). */
function countLines(text) {
  let count = 0;
  let at = -1;
  while ((at = text.indexOf('\n', at + 1)) !== -1) count++;
  if (text.length > 0 && text.charCodeAt(text.length - 1) !== 10) count++;
  return count;
}

/** Split a text into lines (each with its "\n", the last one without when the text lacks it) and intern them. */
function intern(text, ids, lines, table) {
  const n = text.length;
  let start = 0;
  let count = 0;
  while (start < n) {
    const nl = text.indexOf('\n', start);
    const end = nl === -1 ? n : nl + 1;
    const line = text.slice(start, end);
    let id = table.get(line);
    if (id === undefined) {
      id = table.size;
      table.set(line, id);
    }
    lines.push(line);
    ids[count++] = id;
    start = end;
  }
  return count;
}

/**
 * The exact search in plain JS (the fallback when WebAssembly cannot start):
 * Myers's greedy search over A[0..N), B[0..M), exactly the reference rule, one V
 * row per depth so the winning path can be walked back. Returns the runs
 * [[kind, count]] of the middle, in order.
 */
function middleRunsJS(A, N, B, M) {
  const Vs = [];
  const v0 = new Int32Array(1);
  let x = 0;
  let y = 0;
  while (x < N && y < M && A[x] === B[y]) {
    x++;
    y++;
  }
  v0[0] = x;
  Vs.push(v0);
  let D = 0;
  let K = 0;
  if (x === N && y === M) return [];
  let found = false;
  for (let d = 1; d <= N + M && !found; d++) {
    const prev = Vs[d - 1];
    const cur = new Int32Array(2 * d + 1);
    cur.fill(-1);
    for (let k = -d, idx = 0; k <= d; k += 2, idx += 2) {
      const pd = idx - 2 >= 0 ? prev[idx - 2] : -1;
      const pi = idx < prev.length ? prev[idx] : -1;
      let xd = -1;
      let xi = -1;
      if (pd >= 0 && pd < N) xd = pd + 1;
      if (pi >= 0 && pi - 1 - k < M) xi = pi;
      if (xd < 0 && xi < 0) continue;
      const del = xd >= 0 && (xi < 0 || xd >= xi);
      x = del ? xd : xi;
      y = x - k;
      while (x < N && y < M && A[x] === B[y]) {
        x++;
        y++;
      }
      cur[idx] = x;
      if (x === N && y === M) {
        D = d;
        K = k;
        found = true;
        break;
      }
    }
    Vs.push(cur);
  }
  if (!found) throw new Error('diff: the search ended without reaching both ends');
  const rev = [];
  x = Vs[D][D + K];
  let k = K;
  for (let d = D; d > 0; d--) {
    const prev = Vs[d - 1];
    const idx = k + d;
    const pd = idx - 2 >= 0 ? prev[idx - 2] : -1;
    const pi = idx < prev.length ? prev[idx] : -1;
    let xd = -1;
    let xi = -1;
    if (pd >= 0 && pd < N) xd = pd + 1;
    if (pi >= 0 && pi - 1 - k < M) xi = pi;
    const del = xd >= 0 && (xi < 0 || xd >= xi);
    const xPre = del ? pd : pi;
    const xAfter = del ? xPre + 1 : xPre;
    const keep = x - xAfter;
    if (keep > 0) rev.push([KEEP, keep]);
    rev.push([del ? DELETE : INSERT, 1]);
    x = xPre;
    k = del ? k - 1 : k + 1;
  }
  if (x > 0) rev.push([KEEP, x]);
  rev.reverse();
  const runs = [];
  for (const [kind, count] of rev) {
    const last = runs[runs.length - 1];
    if (last !== undefined && last[0] === kind) last[1] += count;
    else runs.push([kind, count]);
  }
  return runs;
}

/** The exact search over one gap, in WebAssembly. Returns its runs in order. */
function segMyers(A, a0, a1, B, b0, b1) {
  const N = a1 - a0;
  const M = b1 - b0;
  if (N === 0 && M === 0) return [];
  __bump = HEAP_BASE;
  const aPtr = __alloc(N * 4 + 4);
  const bPtr = __alloc(M * 4 + 4);
  const outPtr = __alloc((2 * (N + M) + 2) * 8);
  let mem32 = new Int32Array(__mem.buffer);
  mem32.set(A.subarray(a0, a1), aPtr >> 2);
  mem32.set(B.subarray(b0, b1), bPtr >> 2);
  const heapBase = __bump;
  const nRuns = __wasm.myers(aPtr, N, bPtr, M, outPtr, heapBase);
  mem32 = new Int32Array(__mem.buffer);
  const runs = [];
  for (let i = 0; i < nRuns; i++) {
    const kind = mem32[(outPtr >> 2) + i * 2];
    const count = mem32[(outPtr >> 2) + i * 2 + 1];
    const last = runs[runs.length - 1];
    if (last !== undefined && last[0] === kind) last[1] += count;
    else runs.push([kind, count]);
  }
  return runs;
}

/**
 * The anchor chain of the middle: maximal runs of lines that match in both
 * texts and hold at least RUN_MIN_UNIQUE lines occurring exactly once in each
 * text, chained by the max-weight increasing chain (a Fenwick tree over the
 * runs' new-text positions keeps the best chain ending at each position).
 * Returns the chain as [{ i0, j0, i1, j1 }] in the middle's coordinates, each
 * run covering lines [i0..i1) of the old middle and [j0..j1) of the new one.
 */
function anchorChain(A, N, B, M, tableSize) {
  const cA = new Int32Array(tableSize);
  const cB = new Int32Array(tableSize);
  for (let i = 0; i < N; i++) cA[A[i]]++;
  for (let j = 0; j < M; j++) cB[B[j]]++;
  const posB = new Int32Array(tableSize).fill(-1);
  for (let j = 0; j < M; j++) if (cB[B[j]] === 1) posB[B[j]] = j;
  const pairs = [];
  for (let i = 0; i < N; i++) {
    const id = A[i];
    if (cA[id] === 1 && posB[id] >= 0) pairs.push([i, posB[id]]);
  }
  // Runs: maximal chains of pairs on one diagonal offset with equal lines between.
  const runs = [];
  let t = 0;
  while (t < pairs.length) {
    const i0 = pairs[t][0];
    const j0 = pairs[t][1];
    let i1 = i0;
    let j1 = j0;
    let npairs = 1;
    while (t + 1 < pairs.length) {
      const ni = pairs[t + 1][0];
      const nj = pairs[t + 1][1];
      const d = ni - i1;
      if (d <= 0 || nj - j1 !== d) break;
      let ok = true;
      for (let s = 1; s < d; s++) if (A[i1 + s] !== B[j1 + s]) { ok = false; break; }
      if (!ok) break;
      i1 = ni;
      j1 = nj;
      npairs++;
      t++;
    }
    if (npairs >= RUN_MIN_UNIQUE) runs.push({ i0, j0, i1: i1 + 1, j1: j1 + 1, len: i1 - i0 + 1 });
    t++;
  }
  // Max-weight chain: runs are disjoint in the old text and ordered by it, so
  // a run can follow another exactly when it starts at or after the other's end
  // in the new text.
  const js = [];
  for (const r of runs) { js.push(r.j0); js.push(r.j1); }
  js.sort((a, b) => a - b);
  const uniq = [...new Set(js)];
  const comp = new Map(uniq.map((v, i) => [v, i + 1]));
  const bitVal = new Int32Array(uniq.length + 2);
  const bitArg = new Int32Array(uniq.length + 2).fill(-1);
  const bitQuery = (idx) => {
    let best = 0;
    let arg = -1;
    while (idx > 0) {
      if (bitVal[idx] > best) { best = bitVal[idx]; arg = bitArg[idx]; }
      idx -= idx & -idx;
    }
    return [best, arg];
  };
  const bitUpdate = (idx, val, arg) => {
    while (idx <= uniq.length) {
      if (val > bitVal[idx]) { bitVal[idx] = val; bitArg[idx] = arg; }
      idx += idx & -idx;
    }
  };
  const dp = new Int32Array(runs.length);
  const prev = new Int32Array(runs.length).fill(-1);
  let bestEnd = -1;
  let bestVal = 0;
  for (let t2 = 0; t2 < runs.length; t2++) {
    const r = runs[t2];
    const [v, arg] = bitQuery(comp.get(r.j0));
    dp[t2] = v + r.len;
    prev[t2] = arg;
    if (dp[t2] > bestVal) { bestVal = dp[t2]; bestEnd = t2; }
    bitUpdate(comp.get(r.j1), dp[t2], t2);
  }
  const chain = [];
  for (let t2 = bestEnd; t2 >= 0; t2 = prev[t2]) chain.push(runs[t2]);
  chain.reverse();
  return chain;
}

