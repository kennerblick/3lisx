import { expect, test } from "@playwright/test";
import { changes, compare, type Line } from "../src/diff.ts";

const signs = { same: " ", removed: "-", added: "+" };
const show = (lines: Line[]) => lines.map(({ kind, text }) => signs[kind] + text);

test("compares line by line", () => {
  expect(show(compare("a\nb\nc\n", "a\nx\nc\nd\n"))).toEqual([" a", "-b", "+x", " c", "+d"]);
  expect(show(compare("a\nb\n", "b\n"))).toEqual(["-a", " b"]);
  expect(changes(compare("a\n", "a\n"))).toEqual([]);
});

test("shows changes with some lines around them", () => {
  const before = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
  const after = before.replace("2\n", "").replace("9\n", "9\nnew\n");
  const groups = changes(compare(before, after), 1).map(show);
  expect(groups).toEqual([
    [" 1", "-2", " 3"],
    [" 9", "+new"],
  ]);
  const close = before.replace("2", "x").replace("4", "y");
  expect(changes(compare(before, close), 1).map(show)).toEqual([
    [" 1", "-2", "+x", " 3", "-4", "+y", " 5"],
  ]);
});
