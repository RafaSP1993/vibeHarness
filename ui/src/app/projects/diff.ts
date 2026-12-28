export interface Line {
  kind: 'same' | 'added' | 'removed';
  text: string;
}

/** With more pairs of lines than this, everything in the middle is shown as changed. */
const MOST = 4_000_000;

/** What changes from one text to another, line by line. */
export function diff(before: string, after: string): Line[] {
  const old = before ? before.split('\n') : [];
  const now = after ? after.split('\n') : [];
  let start = 0;
  while (start < old.length && start < now.length && old[start] === now[start]) start++;
  let end = 0;
  const left = Math.min(old.length, now.length) - start;
  while (end < left && old[old.length - 1 - end] === now[now.length - 1 - end]) end++;
  return [
    ...lines('same', old.slice(0, start)),
    ...middle(old.slice(start, old.length - end), now.slice(start, now.length - end)),
    ...lines('same', old.slice(old.length - end)),
  ];
}

const lines = (kind: Line['kind'], texts: string[]): Line[] =>
  texts.map((text) => ({ kind, text }));

/** The longest list of lines in common stays the same. */
function middle(old: string[], now: string[]): Line[] {
  if (old.length * now.length > MOST) return [...lines('removed', old), ...lines('added', now)];
  const width = now.length + 1;
  // How many lines are in common from each pair of positions to the end.
  const common = new Uint32Array((old.length + 1) * width);
  for (let i = old.length - 1; i >= 0; i--) {
    for (let j = now.length - 1; j >= 0; j--) {
      common[i * width + j] =
        old[i] === now[j]
          ? common[(i + 1) * width + j + 1] + 1
          : Math.max(common[(i + 1) * width + j], common[i * width + j + 1]);
    }
  }
  const result: Line[] = [];
  let i = 0;
  let j = 0;
  while (i < old.length && j < now.length) {
    if (old[i] === now[j]) {
      result.push({ kind: 'same', text: old[i++] });
      j++;
    } else if (common[(i + 1) * width + j] >= common[i * width + j + 1]) {
      result.push({ kind: 'removed', text: old[i++] });
    } else {
      result.push({ kind: 'added', text: now[j++] });
    }
  }
  return [...result, ...lines('removed', old.slice(i)), ...lines('added', now.slice(j))];
}
