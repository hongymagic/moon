export type JumpKeyResult =
  | { kind: "match"; index: number }
  | { kind: "prefix"; prefix: string }
  | { kind: "invalid" };

const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

export function jumpLabels(count: number): string[] {
  if (!Number.isInteger(count) || count < 1 || count > 676) {
    return [];
  }

  const labels: string[] = [];

  for (let i = 0; i < count; i++) {
    if (count <= 26) {
      labels.push(LETTERS[i]);
      continue;
    }

    const first = Math.floor(i / 26);
    const second = i % 26;
    labels.push(`${LETTERS[first]}${LETTERS[second]}`);
  }

  return labels;
}

export function jumpKey(
  labels: string[],
  prefix: string,
  key: string,
): JumpKeyResult {
  if (!/^[a-z]$/i.test(key)) {
    return { kind: "invalid" };
  }

  const fullPrefix = prefix + key.toUpperCase();

  const exactIndex = labels.indexOf(fullPrefix);
  if (exactIndex >= 0) {
    return { kind: "match", index: exactIndex };
  }

  const hasPrefix = labels.some((label) => label.startsWith(fullPrefix));
  if (hasPrefix) {
    return { kind: "prefix", prefix: fullPrefix };
  }

  return { kind: "invalid" };
}
