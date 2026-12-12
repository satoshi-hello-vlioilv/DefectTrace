// 値の整え方（columns.rs の format_value）の試験の答えを、版 4.14 の JS（program/app/static/lotscope/lotlist-columns.js の
// parseDateTime・formatDate・formatValue）そのものに計算させて作る。
//   TZ=Asia/Tokyo node desktop/ui/src/views/lottable/columns_cases.mjs > desktop/ui/src/views/lottable/columns_cases.json
// 答えの形: [書式, 値, 答え]。Rust の試験（columns.rs）が同じ物を突き合わせる。
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const src = readFileSync(`${here}../../../../../program/app/static/lotscope/lotlist-columns.js`, "utf8");
const cut = (from, to) => src.slice(src.indexOf(from), src.indexOf(to));
const body = cut("  const DOW =", "  function format(t, c, v)");
const TPA = { pad2: (n) => String(n).padStart(2, "0") };
const formatValue = new Function("TPA", `${body}; return formatValue;`)(TPA);

const nums = ["1234.5", "-0.245", "0.245", "1.005", "1,234,567.891", "12", "0", "-0", "1e21", "1e-7", "123456789.123456789", " 42 ", "0x1A",
  "abc", "12abc", "3.14159", "999.995", "-1234.5", "0.1", ".5", "5.", "1e3", "Infinity"];
const nfs = [{ kind: "number" }, { kind: "number", decimals: "" }, { kind: "number", decimals: 0 }, { kind: "number", decimals: "2" },
  { kind: "number", decimals: 3, thousands: true }, { kind: "number", thousands: true, prefix: "¥", suffix: " 円" }, { kind: "number", decimals: 6 }];
const dates = ["2026/10/25 22:03:53", "2026-1-5", "2026年10月25日", "26/10/25 08:05", "20261025", "20261025 7:05", "2026/02/30", "08:15",
  "8:15:30", "2026/10/25T22:03", "abc", "2026.10.25 13:00:00 extra", "26-1-2"];
const dfs = ["yyyy/MM/dd", "yyyy/MM/dd HH:mm", "yyyy/MM/dd HH:mm:ss", "yy/MM/dd HH:mm", "MM/dd", "M月d日", "yyyy年M月d日(ddd)", "HH:mm",
  "dddd h:m:s tt", "'yyyy' yyyy", "hh時"].map((pattern) => ({ kind: "datetime", pattern }));
const out = [];
for (const f of nfs) for (const v of nums) out.push([f, v, formatValue(f, v)]);
for (const f of dfs) for (const v of dates) out.push([f, v, formatValue(f, v)]);
for (const v of ["  a b  ", "", "x"]) out.push([{ kind: "text", prefix: "[", suffix: "]" }, v, formatValue({ kind: "text", prefix: "[", suffix: "]" }, v)]);
out.push([{}, " raw ", formatValue({}, " raw ")]);
out.push([{ kind: "number" }, null, formatValue({ kind: "number" }, null)]);
process.stdout.write(JSON.stringify(out, null, 0).replace(/\],\[/g, "],\n[") + "\n");
