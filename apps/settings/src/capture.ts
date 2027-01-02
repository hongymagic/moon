export type CaptureRow = { path: string; process: string };

export function moveCaptureRow(
  rows: CaptureRow[],
  from: number,
  to: number,
): CaptureRow[] {
  if (
    from < 0 ||
    from >= rows.length ||
    to < 0 ||
    to >= rows.length ||
    from === to
  ) {
    return rows;
  }

  const next = rows.slice();
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item!);

  return next;
}

// Report every conflict, including a repeated app that also belongs to another
// workspace. The native host checks that a captured path is still accessible.
export function captureProblems(
  rows: CaptureRow[],
  other: ReadonlyMap<string, string>,
  unavailable: ReadonlySet<string>,
): string[] {
  const basenameCounts = new Map<string, number>();
  for (const row of rows) {
    const base = launchName(row.path).toLowerCase();
    if (base) basenameCounts.set(base, (basenameCounts.get(base) ?? 0) + 1);
  }
  return rows.map(({ path, process }) => {
    if (!path)
      return process
        ? `Cannot read ${process}. Browse for a local executable or remove this row.`
        : "";
    if (!validLaunchPath(path))
      return "Enter a full drive-letter path to an .exe file, up to 259 characters, without quotes or arguments.";
    const name = launchName(path);
    const key = name.toLowerCase();
    const conflict = other.get(key);
    const problems: string[] = [];
    if (unavailable.has(path))
      problems.push(
        "This file is unavailable. Choose a local executable or remove this row.",
      );
    if (conflict) problems.push(`${name} is already assigned to ${conflict}.`);
    if ((basenameCounts.get(key) ?? 0) > 1)
      problems.push(`${name} is already in this list.`);
    return problems.join(" ");
  });
}

export function launchName(path: string): string {
  return path
    .split("\\")
    .at(-1)!
    .replace(/\.exe$/i, "");
}
// Mirror moon-core's portable Win32 path checks. The native host validates
// again before saving. Never truncate an executable path to fit a limit.
function validLaunchPath(path: string): boolean {
  if (
    !/^[a-z]:\\/i.test(path) ||
    path.length > 259 ||
    !/\.exe$/i.test(path) ||
    !launchName(path).trim()
  )
    return false;
  return path
    .slice(3)
    .split("\\")
    .every((part) => {
      const base = part.split(".")[0].trimEnd();
      return (
        part.length > 0 &&
        !/[ .]$/.test(part) &&
        !/[\p{Cc}<>:"/|?*]/u.test(part) &&
        !/^(con(in\$|out\$)?|prn|aux|nul|(com|lpt)[1-9¹²³])$/i.test(base)
      );
    });
}
