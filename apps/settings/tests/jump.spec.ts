import { test, expect } from "@playwright/test";
import { jumpKey, jumpLabels } from "../src/jump";

test("Jump labels never turn a complete choice into a prefix", () => {
  expect(jumpLabels(26).join("")).toBe("ABCDEFGHIJKLMNOPQRSTUVWXYZ");
  expect(jumpLabels(0)).toEqual([]);
  expect(jumpLabels(677)).toEqual([]);
  for (const count of [1, 26, 27, 52, 676]) {
    const labels = jumpLabels(count);
    expect(new Set(labels).size).toBe(count);
    expect(
      labels.every((label) => label.length === (count <= 26 ? 1 : 2)),
    ).toBeTruthy();
    expect(jumpLabels(count)).toEqual(labels);
  }
  const labels = jumpLabels(676);
  expect(jumpKey(labels, "", "z")).toEqual({ kind: "prefix", prefix: "Z" });
  expect(jumpKey(labels, "Z", "Z")).toEqual({ kind: "match", index: 675 });
  expect(jumpKey(labels, "", "AA")).toEqual({ kind: "invalid" });
  expect(jumpKey(jumpLabels(27), "B", "b")).toEqual({ kind: "invalid" });
});
