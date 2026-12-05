#!/usr/bin/env python3
"""Generate Rust table modules from the Shine 4.0 C sources in ref/shine40.

Outputs (deterministic, formatted for rustfmt-stable diffs):
  crate/src/tables40.rs   - tables.c + precomputed_tables.c + huffman.c data
  crate/src/psy_tables.rs - psy_tables.h data
Re-run after bumping the ref/shine40 submodule pin. Values are copied
verbatim from the C initializers; shine_enwindow's decimal literals are
converted with the same double->i32 truncation tables.c's SHINE_EW macro
performs ((int32_t)(x * 0x7fffffff)), verified against a compiled dump
in tests (see tables40::tests::enwindow_spot_check via oracle printout).
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIB = ROOT / "ref" / "shine40" / "src" / "lib"
OUT_TABLES = ROOT / "crate" / "src" / "tables40.rs"
OUT_PSY = ROOT / "crate" / "src" / "psy_tables.rs"

# ---- C #define evaluation (plain integer expressions only) ----
defines = {
    "MAX_STEPSIZE": "45 - 8",  # types.h: (45 - MDCT_HEADROOM_STEPS)
    "MDCT_HEADROOM_STEPS": "8",
    "QUANT_EXACT_MAX": "64",
    "QUANT_SPLIT_LINES": "260",
    "HTN": "34",
    "HUFFMAN_CHOICES": "8",
}


def load_defines(text):
    for m in re.finditer(r"#define\s+(\w+)\s+([^\n/]+)", text):
        name, expr = m.group(1), m.group(2).strip()
        if re.fullmatch(r"[0-9a-zA-Z_+\-*/() ]+", expr) and "PSY_SPREAD_ROW" != name:
            defines[name] = expr


def eval_dim(expr):
    expr = expr.strip()
    if not expr:
        return None
    # substitute defines until stable
    for _ in range(20):
        new = re.sub(r"[A-Za-z_]\w*", lambda m: defines.get(m.group(0), m.group(0)), expr)
        if new == expr:
            break
        expr = new
    return eval(expr, {"__builtins__": {}}, {})


def parse_ints(body):
    body = re.sub(r"/\*.*?\*/", " ", body, flags=re.S)
    body = re.sub(r"//[^\n]*", " ", body)
    vals = []
    for tok in re.findall(r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*", body):
        t = tok.rstrip("uUlL")
        vals.append(int(t, 0))
    return vals


def extract_arrays(text):
    """Yield (ctype, name, dims, flat_values) for each const array init."""
    pat = re.compile(
        r"(?:static\s+)?const\s+((?:unsigned\s+char)|[A-Za-z_]\w*)\s+([A-Za-z_]\w*)((?:\s*\[[^\]]*\])*)\s*=\s*\{"
    )
    for m in pat.finditer(text):
        ctype, name, dimtxt = m.group(1), m.group(2), m.group(3)
        start = m.end() - 1  # at '{'
        depth = 0
        i = start
        while i < len(text):
            if text[i] == "{":
                depth += 1
            elif text[i] == "}":
                depth -= 1
                if depth == 0:
                    break
            i += 1
        body = text[start + 1 : i]
        dims = [eval_dim(d) for d in re.findall(r"\[([^\]]*)\]", dimtxt)]
        yield ctype, name, dims, body


def rust_type(ctype):
    return {
        "int": "i32",
        "int16_t": "i16",
        "int32_t": "i32",
        "uint8_t": "u8",
        "uint16_t": "u16",
        "uint32_t": "u32",
        "uint64_t": "u64",
        "unsigned": "u32",
        "unsigned char": "u8",
        "HUFFBITS": "u16",
    }[ctype]


def fmt_val(v, rtype):
    if rtype == "i32" and v == -(2**31):
        return "i32::MIN"
    if rtype == "i16" and v == -(2**15):
        return "i16::MIN"
    return str(v)


def reshape(vals, dims):
    if not dims or len(dims) == 1:
        return vals
    n = dims[-1]
    return [reshape(vals[i * n : (i + 1) * n], dims[1:]) for i in range(len(vals) // n)]


def emit_array(out, name, rtype, dims, vals, per_line=8, body=None):
    if dims and any(d is None for d in dims):
        dims = [len(vals)]  # unsized C array (huffman.c HB/l tables)
    if body is not None and dims and len(dims) >= 2:
        rows = groups(body)
        if len(rows) == dims[0]:
            rest = 1
            for d in dims[1:]:
                rest *= d
            padded = []
            for r in rows:
                rv = parse_ints(r)
                padded += (rv + [0] * rest)[:rest]
            vals = padded
    if dims:
        total = 1
        for d in dims:
            total *= d
        if len(vals) != total:
            raise SystemExit(f"{name}: {len(vals)} values but dims {dims} expect {total}")
    shaped = reshape(vals, dims)
    if not dims:
        dims = [len(vals)]
    type_txt = rtype
    for d in reversed(dims):
        type_txt = f"[{type_txt}; {d}]"

    def render(node, depth):
        if isinstance(node, list):
            if node and isinstance(node[0], list):
                inner = ",\n".join("    " * (depth + 1) + render(x, depth + 1) for x in node)
                return "[\n" + inner + ",\n" + "    " * depth + "]"
            parts = [fmt_val(x, rtype) for x in node]
            lines = []
            for i in range(0, len(parts), per_line):
                lines.append(", ".join(parts[i : i + per_line]))
            sep = ",\n" + "    " * (depth + 1)
            return "[" + sep.join(lines) + ("," if lines else "") + "]"
        return fmt_val(node, rtype)

    out.append(f"pub const {name.upper()}: {type_txt} = {render(shaped, 0)};\n")


def groups(body):
    """Top-level brace groups of an initializer body (for struct arrays)."""
    res = []
    depth = 0
    start = None
    for i, ch in enumerate(body):
        if ch == "{":
            if depth == 0:
                start = i
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0 and start is not None:
                res.append(body[start + 1 : i])
                start = None
    return res


def main():
    tables_c = (LIB / "tables.c").read_text()
    precomp_c = (LIB / "precomputed_tables.c").read_text()
    psy_h = (LIB / "psy_tables.h").read_text()
    huffman_c = (LIB / "huffman.c").read_text()
    for t in (tables_c, precomp_c, psy_h, huffman_c):
        load_defines(t)

    # ---------- tables40.rs ----------
    out = [
        "//! Constant tables ported from Shine 4.0 `tables.c`,\n"
        "//! `precomputed_tables.c` and the Huffman data in `huffman.c`.\n"
        "//! Generated by `scripts/gen_tables40.py`; do not edit by hand.\n"
        "#![allow(clippy::large_const_arrays)]\n"
    ]
    handled = set()
    for text in (tables_c, precomp_c):
        for ctype, name, dims, body in extract_arrays(text):
            if name == "shine_enwindow":
                continue
            if name in ("shine_huffman_choice", "shine_huffman_table"):
                continue
            handled.add(name)
            emit_array(out, name, rust_type(ctype), dims, parse_ints(body), body=body)

    # shine_enwindow: decimal literals via SHINE_EW(x) = (int32_t)(x * 0x7fffffff)
    m = re.search(r"shine_enwindow\[\]\s*=\s*\{(.*?)\};", tables_c, re.S)
    assert m is not None
    decs = re.findall(r"-?\d+\.\d+", m.group(1))
    enwindow = [int(float(d) * 2147483647) for d in decs]
    assert len(enwindow) == 512, len(enwindow)
    emit_array(out, "shine_enwindow", "i32", [512], enwindow)

    # Huffman HB/l arrays from huffman.c
    for ctype, name, dims, body in extract_arrays(huffman_c):
        if name == "shine_huffman_table":
            continue
        emit_array(out, name, rust_type(ctype), dims, parse_ints(body), body=body)

    # shine_huffman_choice struct array
    for _ct, name, dims, body in extract_arrays(precomp_c):
        if name != "shine_huffman_choice":
            continue
        out.append(
            "/// One class of big-value Huffman tables (C `shine_huffman_choice_t`).\n"
            "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub struct ShineHuffmanChoice {\n"
            "    pub count: u8,\n    pub stride: u8,\n    pub offset: u16,\n"
            "    pub tables: [u8; 8],\n}\n"
        )
        entries = []
        for g in groups(body):
            # either "0" or "c, s, o, {t...}"
            inner = re.search(r"\{([^{}]*)\}\s*$", g.strip())
            if inner:
                head = parse_ints(g[: inner.start()])
                tabs = parse_ints(inner.group(1))
            else:
                head = parse_ints(g)
                tabs = []
            while len(head) < 3:
                head.append(0)
            tabs = (tabs + [0] * 8)[:8]
            entries.append(
                "    ShineHuffmanChoice { count: %d, stride: %d, offset: %d, tables: [%s] }"
                % (head[0], head[1], head[2], ", ".join(map(str, tabs)))
            )
        out.append("pub const SHINE_HUFFMAN_CHOICE: [ShineHuffmanChoice; 16] = [\n"
                   + ",\n".join(entries) + ",\n];\n")

    # shine_huffman_table descriptors from huffman.c
    out.append(
        "/// Huffman code table descriptor (C `struct huffcodetab`). Unused tables\n"
        "/// (0, 4, 14) have empty slices and zero lengths.\n"
        "#[derive(Debug, Clone, Copy)]\npub struct HuffCodeTab {\n"
        "    pub xlen: u32,\n    pub ylen: u32,\n    pub linbits: u32,\n"
        "    pub linmax: u32,\n    pub table: &'static [u16],\n"
        "    pub hlen: &'static [u8],\n}\n"
    )
    m = re.search(r"shine_huffman_table\[HTN\]\s*=\s*\{(.*?)\n\};", huffman_c, re.S)
    assert m is not None
    entries = []
    for g in groups(m.group(1)):
        parts = [p.strip() for p in g.split(",")]
        xlen, ylen, linbits, linmax = (int(parts[i]) for i in range(4))
        tab = parts[4]
        tab_rs = " &[]" if tab == "NULL" else f" &{tab.upper()}"
        len_rs = " &[]" if parts[5] == "NULL" else f" &{parts[5].upper()}"
        entries.append(
            f"    HuffCodeTab {{ xlen: {xlen}, ylen: {ylen}, linbits: {linbits}, "
            f"linmax: {linmax}, table:{tab_rs}, hlen:{len_rs} }}"
        )
    assert len(entries) == 34, len(entries)
    out.append("pub const SHINE_HUFFMAN_TABLE: [HuffCodeTab; 34] = [\n"
               + ",\n".join(entries) + ",\n];\n")
    OUT_TABLES.write_text("\n".join(out))

    # ---------- psy_tables.rs ----------
    pout = [
        "//! Psychoacoustic model tables ported from Shine 4.0 `psy_tables.h`.\n"
        "//! Generated by `scripts/gen_tables40.py`; do not edit by hand.\n"
        "#![allow(clippy::large_const_arrays)]\n"
    ]
    row_fields = [
        "kbps", "log2_two_msfix", "log2_mask_adjust", "log2_ath_offset",
        "ath_curve", "log2_ath_floor", "minval_depth", "log2_mask_adjust_short",
        "attack_ratio", "attack_ratio_side", "pe_split_power",
        "log2_mask_adjust_2ch", "log2_mask_adjust_short_2ch",
        "log2_mask_adjust_apart", "log2_mask_adjust_short_apart",
    ]
    for ctype, name, dims, body in extract_arrays(psy_h):
        if name == "psy_bitrate_rows":
            pout.append(
                "/// Per-bitrate psy parameters (C `psy_bitrate_row_t`).\n"
                "#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub struct PsyBitrateRow {\n"
                + "".join(f"    pub {f}: i32,\n" for f in row_fields)
                + "}\n"
            )
            entries = []
            for g in groups(body):
                vals = parse_ints(g)
                assert len(vals) == len(row_fields), (len(vals), vals)
                inside = ", ".join(f"{f}: {v}" for f, v in zip(row_fields, vals))
                entries.append(f"    PsyBitrateRow {{ {inside} }}")
            n = eval_dim("PSY_BITRATE_ROWS")
            pout.append(f"pub const PSY_BITRATE_ROWS: [PsyBitrateRow; {n}] = [\n"
                        + ",\n".join(entries) + ",\n];\n")
            continue
        emit_array(pout, name, rust_type(ctype), dims, parse_ints(body), body=body)
    OUT_PSY.write_text("\n".join(pout))
    print(f"wrote {OUT_TABLES} and {OUT_PSY}")


if __name__ == "__main__":
    main()
