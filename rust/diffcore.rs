//! Full-WASM drop-in core for makefun-diff 1.0.0: the host copies the two texts in
//! as UTF-16 and one call does everything -- tokenize, hash-intern the lines,
//! trim the common prefix and suffix, split the middle at anchor runs, solve each
//! gap with the exact Myers greedy search, and write the edit runs out. The
//! search follows exactly the reference rule (same diagonal order, same deletion
//! tie-break, no edge pruning). Line equality is by content, never by hash alone:
//! the intern table verifies every hash hit against the stored line's code units.
//!
//! no_std and no mutable statics: the host hands `solve_all` a heap base in linear
//! memory, and a local bump pointer allocates everything from there, growing
//! linear memory as needed.

#![no_std]

use core::arch::wasm32::{memory_grow, memory_size};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// A bump allocator over linear memory, starting at `base`.
struct Arena {
    bump: usize,
}

impl Arena {
    fn alloc(&mut self, n: usize) -> usize {
        let p = (self.bump + 7) & !7;
        let end = p + n;
        let pages = memory_size(0) * 65536;
        if end > pages {
            let extra_pages = (end - pages + 65535) / 65536;
            if memory_grow(0, extra_pages) as i32 == -1 {
                core::arch::wasm32::unreachable();
            }
        }
        self.bump = end;
        p
    }

    fn alloc_u32_slice(&mut self, len: usize) -> *mut u32 {
        self.alloc(len * 4) as *mut u32
    }

    fn alloc_i32_slice(&mut self, len: usize) -> *mut i32 {
        self.alloc(len * 4) as *mut i32
    }
}

/// FxHash-style mixing over the line's bytes, read 8 at a time.
fn hash_line(ptr: *const u16, len: usize) -> u64 {
    const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;
    let mut h: u64 = 0;
    let bytes = len * 2;
    let p = ptr as *const u8;
    let mut off = 0usize;
    while off + 8 <= bytes {
        let w = unsafe { core::ptr::read_unaligned(p.add(off) as *const u64) };
        h = (h.rotate_left(5) ^ w).wrapping_mul(SEED);
        off += 8;
    }
    while off + 2 <= bytes {
        let w = unsafe { core::ptr::read_unaligned(p.add(off) as *const u16) } as u64;
        h = (h.rotate_left(5) ^ w).wrapping_mul(SEED);
        off += 2;
    }
    if off < bytes {
        let w = unsafe { *p.add(off) } as u64;
        h = (h.rotate_left(5) ^ w).wrapping_mul(SEED);
    }
    h
}

/// Whether the u16 sequences [a_ptr..a_ptr+len) and [b_ptr..b_ptr+len) agree.
fn seq_eq(a_ptr: *const u16, b_ptr: *const u16, len: usize) -> bool {
    for i in 0..len {
        if unsafe { *a_ptr.add(i) } != unsafe { *b_ptr.add(i) } {
            return false;
        }
    }
    true
}

/// One intern-table slot. `id == u32::MAX` marks an empty slot. `ptr` is the
/// absolute byte address of the line's first occurrence (the table is shared by
/// both texts, so an offset into one text would be meaningless for the other).
#[derive(Clone, Copy)]
struct Slot {
    hash: u64,
    ptr: u32,
    len: u32,
    id: u32,
}

/// Tokenize a UTF-16 text into lines. Writes line starts and lengths (in u16 code
/// units, the "\n" included when the line has one) into arena arrays and returns
/// (starts_ptr, lens_ptr, line_count).
fn tokenize(arena: &mut Arena, text: *const u16, len: usize) -> (*const u32, *const u32, usize) {
    // Count the lines first so the arrays are exact.
    let mut count = 0usize;
    let mut at = 0usize;
    while at < len {
        count += 1;
        while at < len && unsafe { *text.add(at) } != 10 {
            at += 1;
        }
        if at < len {
            at += 1;
        }
    }
    let starts = arena.alloc_u32_slice(count.max(1));
    let lens = arena.alloc_u32_slice(count.max(1));
    let mut i = 0usize;
    let mut start = 0usize;
    while start < len {
        let mut end = start;
        while end < len && unsafe { *text.add(end) } != 10 {
            end += 1;
        }
        if end < len {
            end += 1;
        }
        unsafe {
            *starts.add(i) = start as u32;
            *lens.add(i) = (end - start) as u32;
        }
        i += 1;
        start = end;
    }
    (starts, lens, count)
}

/// Intern one side's lines. `ids` (length nlines) is filled with the shared ids;
/// `table`/`cap` is the open-addressing intern table; `next_id` counts ids so far.
fn intern_side(
    arena: &mut Arena,
    text: *const u16,
    starts: *const u32,
    lens: *const u32,
    nlines: usize,
    table: *mut Slot,
    cap: usize,
    next_id: &mut u32,
) -> *mut i32 {
    let ids = arena.alloc_i32_slice(nlines.max(1));
    let mask = cap - 1;
    for i in 0..nlines {
        let s = unsafe { *starts.add(i) } as usize;
        let l = unsafe { *lens.add(i) } as usize;
        let ptr = unsafe { text.add(s) };
        let h = hash_line(ptr, l);
        let mut slot = (h as usize) & mask;
        loop {
            let e = unsafe { &mut *table.add(slot) };
            if e.id == u32::MAX {
                e.hash = h;
                e.ptr = (text as usize + s * 2) as u32;
                e.len = l as u32;
                e.id = *next_id;
                *next_id += 1;
                unsafe { *ids.add(i) = e.id as i32 };
                break;
            }
            if e.hash == h && e.len as usize == l && seq_eq(e.ptr as *const u16, ptr, l) {
                unsafe { *ids.add(i) = e.id as i32 };
                break;
            }
            slot = (slot + 1) & mask;
        }
    }
    ids
}

/// The exact Myers greedy search over A[0..n), B[0..m) (line ids), writing runs as
/// (kind, count) i32 pairs to `out` (kind 0 = keep, 1 = delete, 2 = insert) and
/// returning the run count. `out` must hold at least (n+m+1) pairs.
fn myers_core(a: &[i32], b: &[i32], arena: &mut Arena, out: &mut [i32]) -> i32 {
    let n = a.len();
    let m = b.len();
    if n == 0 && m == 0 {
        return 0;
    }
    // Row pointers: rows[d] is the V row at depth d, length 2d+1, diagonal k at
    // index k + d, holding old lines consumed after the snake, or -1. Only even
    // indices are ever read or written; an unreachable diagonal is written -1
    // where the search meets it, so no row needs pre-filling.
    let rows_ptr = arena.alloc((n + m + 2) * 4);
    let rows = unsafe { core::slice::from_raw_parts_mut(rows_ptr as *mut usize, n + m + 2) };
    let row0 = arena.alloc(4) as *mut i32;
    let mut x: usize = 0;
    let mut y: usize = 0;
    while x < n && y < m && a[x] == b[y] {
        x += 1;
        y += 1;
    }
    unsafe { *row0 = x as i32 };
    rows[0] = row0 as usize;
    if x == n && y == m {
        out[0] = 0;
        out[1] = n as i32;
        return 1;
    }
    let mut found_d: usize = 0;
    let mut found_k: isize = 0;
    let mut found = false;
    let mut d: usize = 1;
    while d <= n + m && !found {
        let prev = rows[d - 1] as *const i32;
        let prev_len = 2 * (d - 1) + 1;
        let cur = arena.alloc((2 * d + 1) * 4) as *mut i32;
        let cur_s = unsafe { core::slice::from_raw_parts_mut(cur, 2 * d + 1) };
        let mut k: isize = -(d as isize);
        while k <= d as isize {
            let idx = (k + d as isize) as usize;
            let pd: i32 = if idx >= 2 {
                unsafe { *prev.add(idx - 2) }
            } else {
                -1
            };
            let pi: i32 = if idx < prev_len {
                unsafe { *prev.add(idx) }
            } else {
                -1
            };
            let mut xd: i32 = -1;
            let mut xi: i32 = -1;
            if pd >= 0 && (pd as usize) < n {
                xd = pd + 1;
            }
            if pi >= 0 && (pi as isize) - 1 - k < m as isize {
                xi = pi;
            }
            if xd < 0 && xi < 0 {
                cur_s[idx] = -1;
                k += 2;
                continue;
            }
            // Deletion wins the tie, exactly as the reference states it.
            let del = xd >= 0 && (xi < 0 || xd >= xi);
            let mut xx: usize = if del { xd as usize } else { xi as usize };
            let mut yy: isize = xx as isize - k;
            while xx < n && yy >= 0 && (yy as usize) < m && a[xx] == b[yy as usize] {
                xx += 1;
                yy += 1;
            }
            cur_s[idx] = xx as i32;
            if xx == n && yy as usize == m {
                found_d = d;
                found_k = k;
                found = true;
                break;
            }
            k += 2;
        }
        rows[d] = cur as usize;
        d += 1;
    }
    if !found {
        core::arch::wasm32::unreachable();
    }
    let scratch_ptr = arena.alloc((2 * (n + m) + 2) * 8);
    let scratch = unsafe { core::slice::from_raw_parts_mut(scratch_ptr as *mut i32, (2 * (n + m) + 2) * 2) };
    let mut sp: usize = 0;
    let mut xx: usize = {
        let row = rows[found_d] as *const i32;
        unsafe { *row.add((found_k + found_d as isize) as usize) as usize }
    };
    let mut k: isize = found_k;
    let mut dd: usize = found_d;
    while dd > 0 {
        let prev = rows[dd - 1] as *const i32;
        let prev_len = 2 * (dd - 1) + 1;
        let idx = (k + dd as isize) as usize;
        let pd: i32 = if idx >= 2 {
            unsafe { *prev.add(idx - 2) }
        } else {
            -1
        };
        let pi: i32 = if idx < prev_len {
            unsafe { *prev.add(idx) }
        } else {
            -1
        };
        let mut xd: i32 = -1;
        let mut xi: i32 = -1;
        if pd >= 0 && (pd as usize) < n {
            xd = pd + 1;
        }
        if pi >= 0 && (pi as isize) - 1 - k < m as isize {
            xi = pi;
        }
        let del = xd >= 0 && (xi < 0 || xd >= xi);
        let x_pre: usize = if del { pd as usize } else { pi as usize };
        let x_after: usize = if del { x_pre + 1 } else { x_pre };
        let keep = xx - x_after;
        if keep > 0 {
            scratch[sp] = 0;
            scratch[sp + 1] = keep as i32;
            sp += 2;
        }
        scratch[sp] = if del { 1 } else { 2 };
        scratch[sp + 1] = 1;
        sp += 2;
        xx = x_pre;
        k = if del { k - 1 } else { k + 1 };
        dd -= 1;
    }
    if xx > 0 {
        scratch[sp] = 0;
        scratch[sp + 1] = xx as i32;
        sp += 2;
    }
    let mut w: usize = 0;
    let mut i = sp;
    while i > 0 {
        i -= 2;
        let kind = scratch[i];
        let count = scratch[i + 1];
        if w >= 2 && out[w - 2] == kind {
            out[w - 1] += count;
        } else {
            out[w] = kind;
            out[w + 1] = count;
            w += 2;
        }
    }
    (w / 2) as i32
}

/// One anchor run: lines [i0..i1) of the old middle match [j0..j1) of the new one.
#[derive(Clone, Copy)]
struct Run {
    i0: i32,
    j0: i32,
    i1: i32,
    j1: i32,
    len: i32,
}

/// The anchor chain of the middle (ids A[0..N), B[0..M)): maximal runs of lines
/// that match in both texts and hold at least 4 lines occurring exactly once in
/// each text, chained by the max-weight increasing chain. Writes the chain into
/// `chain` (capacity >= number of runs) and returns its length.
fn anchor_chain(a: &[i32], b: &[i32], table_size: usize, arena: &mut Arena, chain: &mut [Run]) -> usize {
    let n = a.len();
    let m = b.len();
    // The count arrays start at zero: the arena is reused across calls in one
    // instance, so memory here may hold a previous case's counts.
    let c_a = arena.alloc_u32_slice(table_size.max(1));
    let c_b = arena.alloc_u32_slice(table_size.max(1));
    for i in 0..table_size.max(1) {
        unsafe {
            *c_a.add(i) = 0;
            *c_b.add(i) = 0;
        }
    }
    for i in 0..n {
        unsafe { *c_a.add(a[i] as usize) += 1 };
    }
    for j in 0..m {
        unsafe { *c_b.add(b[j] as usize) += 1 };
    }
    let pos_b = arena.alloc_i32_slice(table_size.max(1));
    for i in 0..table_size {
        unsafe { *pos_b.add(i) = -1 };
    }
    for j in 0..m {
        if unsafe { *c_b.add(b[j] as usize) } == 1 {
            unsafe { *pos_b.add(b[j] as usize) = j as i32 };
        }
    }
    // Unique pairs, in old-text order.
    let pairs_ptr = arena.alloc((n.max(1)) * 8);
    let pairs = unsafe { core::slice::from_raw_parts_mut(pairs_ptr as *mut (i32, i32), n.max(1)) };
    let mut npairs = 0usize;
    for i in 0..n {
        let id = a[i] as usize;
        if unsafe { *c_a.add(id) } == 1 {
            let j = unsafe { *pos_b.add(id) };
            if j >= 0 {
                pairs[npairs] = (i as i32, j);
                npairs += 1;
            }
        }
    }
    // Runs: maximal chains of pairs on one diagonal offset with equal lines between.
    let runs_ptr = arena.alloc((npairs.max(1)) * 20);
    let runs = unsafe { core::slice::from_raw_parts_mut(runs_ptr as *mut Run, npairs.max(1)) };
    let mut nruns = 0usize;
    let mut t = 0usize;
    while t < npairs {
        let (i0, j0) = pairs[t];
        let mut i1 = i0;
        let mut j1 = j0;
        let mut nunique = 1i32;
        while t + 1 < npairs {
            let (ni, nj) = pairs[t + 1];
            let d = ni - i1;
            if d <= 0 || nj - j1 != d {
                break;
            }
            let mut ok = true;
            for s in 1..d {
                if a[(i1 + s) as usize] != b[(j1 + s) as usize] {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
            i1 = ni;
            j1 = nj;
            nunique += 1;
            t += 1;
        }
        if nunique >= 4 {
            runs[nruns] = Run { i0, j0, i1: i1 + 1, j1: j1 + 1, len: i1 - i0 + 1 };
            nruns += 1;
        }
        t += 1;
    }
    // Max-weight chain: runs are disjoint in the old text and ordered by it, so a
    // run can follow another exactly when it starts at or after the other's end in
    // the new text. A Fenwick tree over new-text positions keeps the best chain.
    let bit_n = m + 2;
    let bit_val = arena.alloc_i32_slice(bit_n + 2);
    let bit_arg = arena.alloc_i32_slice(bit_n + 2);
    for i in 0..bit_n + 2 {
        unsafe {
            *bit_val.add(i) = 0;
            *bit_arg.add(i) = -1;
        }
    }
    let dp = arena.alloc_i32_slice(nruns.max(1));
    let pv = arena.alloc_i32_slice(nruns.max(1));
    let mut best_end: i32 = -1;
    let mut best_val: i32 = 0;
    for t2 in 0..nruns {
        let r = runs[t2];
        // Prefix max over j <= r.j0: Fenwick index j0+1.
        let mut idx = (r.j0 + 1) as usize;
        let mut best = 0i32;
        let mut arg = -1i32;
        while idx > 0 {
            let v = unsafe { *bit_val.add(idx) };
            if v > best {
                best = v;
                arg = unsafe { *bit_arg.add(idx) };
            }
            idx -= idx & idx.wrapping_neg();
        }
        let val = best + r.len;
        unsafe {
            *dp.add(t2) = val;
            *pv.add(t2) = arg;
        }
        if val > best_val {
            best_val = val;
            best_end = t2 as i32;
        }
        // Update at j1: Fenwick index j1+1.
        let mut idx2 = (r.j1 + 1) as usize;
        while idx2 <= bit_n {
            if val > unsafe { *bit_val.add(idx2) } {
                unsafe {
                    *bit_val.add(idx2) = val;
                    *bit_arg.add(idx2) = t2 as i32;
                }
            }
            idx2 += idx2 & idx2.wrapping_neg();
        }
    }
    let mut clen = 0usize;
    let mut t2 = best_end;
    while t2 >= 0 {
        chain[clen] = runs[t2 as usize];
        clen += 1;
        t2 = unsafe { *pv.add(t2 as usize) };
    }
    // The chain was collected backwards; reverse it in place.
    for i in 0..clen / 2 {
        let tmp = chain[i];
        chain[i] = chain[clen - 1 - i];
        chain[clen - 1 - i] = tmp;
    }
    clen
}

/// Solve one case whole: tokenize, intern, trim, anchor, solve the gaps.
/// `old_ptr`/`new_ptr` point at UTF-16 code units; lengths are in code units.
/// Writes runs as (kind, count) i32 pairs to `out` (capacity (n+m+1) pairs, where
/// n/m are the texts' line counts) and returns the run count. `heap_base` is
/// where the arena starts; everything comes from there.
#[no_mangle]
pub extern "C" fn solve_all(
    old_ptr: *const u16,
    old_len: i32,
    new_ptr: *const u16,
    new_len: i32,
    out_ptr: *mut i32,
    heap_base: usize,
) -> i32 {
    let old_len = old_len as usize;
    let new_len = new_len as usize;
    let mut arena = Arena { bump: heap_base };
    let out = unsafe { core::slice::from_raw_parts_mut(out_ptr, 2 * (old_len + new_len) + 2) };

    let (o_starts, o_lens, on) = tokenize(&mut arena, old_ptr, old_len);
    let (n_starts, n_lens, nn) = tokenize(&mut arena, new_ptr, new_len);
    // Intern table: open addressing, capacity a power of two at least twice the
    // line count, so the load stays under a half.
    let mut cap = 16usize;
    while cap < 2 * (on + nn + 1) {
        cap <<= 1;
    }
    let table_ptr = arena.alloc(cap * 24);
    let table = table_ptr as *mut Slot;
    for i in 0..cap {
        unsafe {
            (*table.add(i)).id = u32::MAX;
        }
    }
    let mut next_id: u32 = 0;
    let a_ids = intern_side(&mut arena, old_ptr, o_starts, o_lens, on, table, cap, &mut next_id);
    let b_ids = intern_side(&mut arena, new_ptr, n_starts, n_lens, nn, table, cap, &mut next_id);
    let table_size = next_id as usize;
    let a_full = unsafe { core::slice::from_raw_parts(a_ids, on) };
    let b_full = unsafe { core::slice::from_raw_parts(b_ids, nn) };

    // The common prefix, then the common suffix of what is left.
    let mut prefix = 0usize;
    while prefix < on && prefix < nn && a_full[prefix] == b_full[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < on - prefix && suffix < nn - prefix && a_full[on - 1 - suffix] == b_full[nn - 1 - suffix] {
        suffix += 1;
    }
    let n = on - prefix - suffix;
    let m = nn - prefix - suffix;
    let a_mid = &a_full[prefix..prefix + n];
    let b_mid = &b_full[prefix..prefix + m];

    // The runs of the whole case: prefix keep, anchors plus exact gaps, suffix keep.
    let mut w: usize = 0;
    let push = |kind: i32, count: i32, out: &mut [i32], w: &mut usize| {
        if count <= 0 {
            return;
        }
        if *w >= 2 && out[*w - 2] == kind {
            out[*w - 1] += count;
        } else {
            out[*w] = kind;
            out[*w + 1] = count;
            *w += 2;
        }
    };
    push(0, prefix as i32, out, &mut w);
    if n > 0 || m > 0 {
        // Anchor chain (capacity: one run per unique pair at most).
        let chain_cap = a_mid.len().max(1);
        let chain_ptr = arena.alloc(chain_cap * 20);
        let chain = unsafe { core::slice::from_raw_parts_mut(chain_ptr as *mut Run, chain_cap) };
        let clen = anchor_chain(a_mid, b_mid, table_size, &mut arena, chain);
        // Gap runs scratch: one segment's runs at a time.
        let gap_cap = 2 * (n + m) + 2;
        let gap_ptr = arena.alloc(gap_cap * 8);
        let gap = unsafe { core::slice::from_raw_parts_mut(gap_ptr as *mut i32, gap_cap * 2) };
        let mut ai = 0usize;
        let mut bj = 0usize;
        for ci in 0..clen {
            let c = chain[ci];
            let nr = myers_core(&a_mid[ai..c.i0 as usize], &b_mid[bj..c.j0 as usize], &mut arena, gap);
            for k in 0..nr as usize {
                push(gap[k * 2], gap[k * 2 + 1], out, &mut w);
            }
            push(0, c.i1 - c.i0, out, &mut w);
            ai = c.i1 as usize;
            bj = c.j1 as usize;
        }
        let nr = myers_core(&a_mid[ai..n], &b_mid[bj..m], &mut arena, gap);
        for k in 0..nr as usize {
            push(gap[k * 2], gap[k * 2 + 1], out, &mut w);
        }
    }
    push(0, suffix as i32, out, &mut w);
    (w / 2) as i32
}

/// The exact Myers search over id arrays, for the host-side segment path.
/// (Kept so the entry can still solve a gap from JS when it must.)
#[no_mangle]
pub extern "C" fn myers(
    a_ptr: *const i32,
    n: i32,
    b_ptr: *const i32,
    m: i32,
    out_ptr: *mut i32,
    heap_base: usize,
) -> i32 {
    let n = n as usize;
    let m = m as usize;
    let a = unsafe { core::slice::from_raw_parts(a_ptr, n) };
    let b = unsafe { core::slice::from_raw_parts(b_ptr, m) };
    let out = unsafe { core::slice::from_raw_parts_mut(out_ptr, 2 * (n + m) + 2) };
    let mut arena = Arena { bump: heap_base };
    myers_core(a, b, &mut arena, out)
}
