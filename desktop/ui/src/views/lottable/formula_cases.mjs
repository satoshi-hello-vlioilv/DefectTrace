// 式（formula.rs）の試験の答えを、版 4.14 の JS（program/app/static/lotscope/list-formula.js）そのものに計算させて作る。
//   node desktop/ui/src/views/lottable/formula_cases.mjs > desktop/ui/src/views/lottable/formula_cases.json
// 答えの形: 誤り "ERR:<言葉>"・空 null・数 "N:<JS の String(数)>"・字 "S:<字>"。Rust の試験（formula.rs）が同じ形で突き合わせる。
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = fileURLToPath(new URL(".", import.meta.url));
const src = readFileSync(`${here}../../../../../program/app/static/lotscope/list-formula.js`, "utf8");
const box = { window: {} };
vm.createContext(box);
vm.runInContext(src, box);
const F = box.window.WL.formula;

const row = { 品名: "A5182-H19", 板厚: "0.245", 幅: "1,650", 数量: "120", コード: "010", 空: "", 日時: "2026/10/25 22:03:53",
  終わり: "2026-10-26 01:15", 時刻: "08:15", 全角: "ＡＢＣ１２３　ｶﾞｷﾞｸﾞ", 区分: "X", 文: "a-b-c-d", 負: "-3.5", 釜: "325", 基準: "2026/10/25" };
const cases = [
  "[板厚] * 1000", "[幅] / 3", "[数量] + 5", "[品名] + '-' + [区分]", "[コード] = 10", "[コード] = '010'", "[数量] > 100",
  "[数量] > '99'", "[空] = ''", "not [空]", "[数量] and [空]", "[数量] or [空]", "-[負]", "[数量] % 7", "[数量] / 0", "0.1 + 0.2",
  "1 / 3", "2 * 3 + 4 * 5", "(2 + 3) * 4", "if([数量] > 100, '大', '小')", "if([空], 1)", "round([板厚], 2)", "round(2.5, 0)",
  "round(-2.5, 0)", "round(1.005, 2)", "abs([負])", "num('12abc')", "num('abc')", "text(12.50)", "len([品名])", "len('𠮷野家')",
  "left([品名], 5)", "right([品名], 3)", "right([品名], 0)", "left([品名], 2.7)", "mid([品名], 7)", "mid([品名], 7, 2)", "mid([品名], 0, 3)",
  "find([品名], '-')", "find([品名], 'Z')", "split([文], '-', 3)", "split([文], '-', 9)", "split([文], '', 1)", "trim('  a b  ')",
  "upper('abc')", "lower('ABC')", "concat([品名], '/', [区分], 1)", "coalesce([空], [区分])", "coalesce([空], [なし])",
  "replace([文], '-', '+')", "replace('abc', '', '-')", "extract([品名], '[0-9]+')", "extract([品名], '([A-Z])([0-9]+)', 2)",
  "extract([品名], 'Z+')", "match([品名], '^A')", "match([品名], '^B')", "regreplace([品名], '([A-Z])([0-9]+)', '$2$1')",
  "regreplace([文], '-', '$$')", "regcount([文], '[a-z]')", "contains([品名], 'H19')", "startswith([品名], 'A5')", "endswith([品名], '9')",
  "cmp('5', '05')", "cmp('1,000', 999)", "cmp('a', 'b')", "hankaku([全角])", "padleft('7', 3)", "padleft('7', 5, 'ab')", "padleft('12345', 3)",
  "count([文], '-')", "count([文], '')", "lenb('aｱあ')", "rept('ab', 3)", "rept('', 5)", "min(3, '1', [空], 'x')", "max([数量], 7, '200')",
  "sum(1, 2, '3')", "avg(1, 2, 4)", "sum([空])", "int(-2.5)", "ceil(2.1)", "roundup(2.111, 2)", "roundup(-2.111, 2)", "rounddown(2.119, 2)",
  "roundup(1.1)", "sqrt(16)", "sqrt(-1)", "isnum([コード])", "isnum('10')", "isnum(' 10 ')", "isblank([空])", "isblank(' ')",
  "ifs([数量] > 200, 'a', [数量] > 100, 'b', 'c')", "ifs(0, 'a')", "switch([区分], 'Y', 1, 'X', 2, 3)", "switch([区分], 'Y', 1)",
  "year([日時])", "month([日時])", "day([日時])", "hour([日時])", "minute([時刻])", "year([時刻])", "weekday([日時])", "date([日時])",
  "date('20261025')", "date('26/1/5')", "date('2026年2月30日')", "datediff([日時], [終わり], 'm')", "datediff([日時], [終わり])",
  "datediff([日時], [終わり], 'h')", "datediff([日時], [終わり], 'x')", "kamadate([釜], [基準])", "kamadate('151', '2026/1/3')",
  "kamadate('999', [基準])", "conv('表', [区分])", "[なし]", "1e3", "2 ^ 3", "foo(1)", "round(1)", "if(1)", "[未完", "'未完", "(1 + 2",
  "1 2", "match([品名], '(a+)+')", "extract([品名], '.*.*.*')", "", "  ", "[数量] >= 120 and [区分] <> 'Y'", "[品名] = 'A5182-H19'",
  "100000000000000000000 * 100", "0.0000001 * 1", "[幅] * 2", "'10' + '20'", "'10' + 'x'", "[空] + 1", "[空] * 1", "not 0", "- 'x'",
  "1 != 2", "'b' > 'a'", "'10' < '9'", "10 < 9", "round([板厚] * 3, 3)",
];
const out = cases.map((s) => {
  const chk = F.check(s);
  let r;
  if (!chk.ok) r = `ERR:${chk.error}`;
  else {
    const v = F.compile(s).run(row);
    r = v == null ? null : typeof v === "number" ? `N:${String(v)}` : `S:${String(v)}`;
  }
  return { src: s, row, out: r };
});
process.stdout.write(JSON.stringify(out, null, 1) + "\n");
