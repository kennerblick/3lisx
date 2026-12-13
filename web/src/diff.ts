export interface Line {
  kind: "same" | "removed" | "added";
  text: string;
}

/** The shortest way from one text to the other, line by line. */
export function compare(before: string, after: string): Line[] {
  const [a, b] = [linesOf(before), linesOf(after)];
  // ponytail: needs memory for both lengths multiplied, replace it for files of 10,000 lines.
  const common = Array.from({ length: a.length + 1 }, () => new Uint32Array(b.length + 1));
  const at = (i: number, j: number) => common[i]?.[j] ?? 0;
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i]![j] = a[i] === b[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
    }
  }

  const lines: Line[] = [];
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    if (i < a.length && a[i] === b[j]) {
      lines.push({ kind: "same", text: a[i]! });
      i++;
      j++;
    } else if (i < a.length && (j === b.length || at(i + 1, j) >= at(i, j + 1))) {
      lines.push({ kind: "removed", text: a[i]! });
      i++;
    } else {
      lines.push({ kind: "added", text: b[j]! });
      j++;
    }
  }
  return lines;
}

/** Groups of changed lines with some unchanged ones around them. */
export function changes(lines: Line[], around = 3): Line[][] {
  const groups: Line[][] = [];
  let end = -1;
  for (const [index, line] of lines.entries()) {
    if (line.kind === "same") {
      continue;
    }
    const start = Math.max(index - around, end);
    if (start > end || groups.length === 0) {
      groups.push([]);
    }
    const next = Math.min(index + around + 1, lines.length);
    groups.at(-1)?.push(...lines.slice(Math.max(start, 0), next));
    end = next;
  }
  return groups;
}

function linesOf(text: string): string[] {
  return text.replace(/\n$/, "").split("\n");
}
