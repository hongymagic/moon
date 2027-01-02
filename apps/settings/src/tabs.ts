export function nextTabIndex(
  key: string,
  current: number,
  count: number,
): number | undefined {
  if (count < 1 || current < 0 || current >= count) return undefined;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  if (key !== "ArrowLeft" && key !== "ArrowRight") return undefined;
  return (current + (key === "ArrowRight" ? 1 : -1) + count) % count;
}
