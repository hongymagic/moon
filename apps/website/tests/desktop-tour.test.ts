import assert from "node:assert/strict";
import test from "node:test";
import {
  arrange,
  dropZone,
  directionFromFocus,
  initialDesktop,
  shortcutAction,
  updateDesktop,
} from "../components/desktop-state";

test("adjacent workspaces take a quarter turn across the barrel seam", () => {
  const fourth = updateDesktop(initialDesktop, { type: "workspace", workspace: 4 });
  assert.equal(fourth.turn, -1);

  const first = updateDesktop(fourth, { type: "workspace", workspace: 1 });
  assert.equal(first.turn, 0);

  const second = updateDesktop(first, { type: "workspace", workspace: 2 });
  const third = updateDesktop(second, { type: "workspace", workspace: 3 });
  assert.equal(third.turn, 2);
  assert.equal(updateDesktop(third, { type: "workspace", workspace: 3 }), third);
});

test("focus stays with the window through a swap and a workspace round trip", () => {
  const opened = updateDesktop(initialDesktop, { type: "open-notes" });
  assert.equal(opened.spaces[1].focused, 1);

  const swapped = updateDesktop(opened, { type: "move", direction: "left" });
  assert.equal(swapped.spaces[1].swapped, true);
  assert.equal(swapped.spaces[1].focused, 1);
  assert.equal(updateDesktop(swapped, { type: "move", direction: "left" }), swapped);

  const away = updateDesktop(swapped, { type: "workspace", workspace: 2 });
  const back = updateDesktop(away, { type: "workspace", workspace: 1 });
  assert.deepEqual(back.spaces[1], swapped.spaces[1]);

  const closed = updateDesktop(back, { type: "open-notes" });
  assert.equal(closed.spaces[1].secondOpen, false);
  assert.equal(closed.spaces[1].focused, 0);
});

test("browser shortcuts use Moon’s Alt bindings and leave other chords alone", () => {
  const event = { altKey: true, ctrlKey: false, metaKey: false, shiftKey: false };
  assert.deepEqual(shortcutAction({ ...event, code: "Digit2", key: "2" }), {
    type: "workspace",
    workspace: 2,
  });
  assert.deepEqual(shortcutAction({ ...event, code: "KeyL", key: "l" }), {
    type: "focus",
    direction: "right",
  });
  assert.deepEqual(shortcutAction({ ...event, shiftKey: true, code: "KeyH", key: "H" }), {
    type: "move",
    direction: "left",
  });
  assert.deepEqual(shortcutAction({ ...event, shiftKey: true, code: "Space", key: " " }), {
    type: "float",
  });
  assert.equal(shortcutAction({ ...event, ctrlKey: true, code: "KeyL", key: "l" }), undefined);
  assert.equal(shortcutAction({ ...event, code: "Tab", key: "Tab" }), undefined);
});

test("the guide moves with its workspace while the demo window keeps focus", () => {
  const moved = updateDesktop(initialDesktop, { type: "move-guide" });
  assert.equal(moved.spaces[1].guideOnRight, true);
  assert.equal(moved.spaces[1].focused, initialDesktop.spaces[1].focused);

  const away = updateDesktop(moved, { type: "workspace", workspace: 2 });
  assert.equal(away.spaces[2].guideOnRight, false);
  const back = updateDesktop(away, { type: "workspace", workspace: 1 });
  assert.equal(back.spaces[1].guideOnRight, true);
  assert.equal(updateDesktop(back, { type: "move-guide" }).spaces[1].guideOnRight, false);
});

test("target edges split, the middle swaps, and releases outside the target cancel", () => {
  assert.equal(dropZone(0.25, 0.5), "left");
  assert.equal(dropZone(0.6, 0.5), "center");
  assert.equal(dropZone(0.75, 0.3), "right");
  assert.equal(dropZone(0.1, 0.05), "up");
  assert.equal(dropZone(0.8, 0.95), "down");
  assert.equal(dropZone(-0.1, 0.2), null);
  assert.equal(dropZone(0.2, 1.01), null);
  assert.equal(dropZone(NaN, 0.4), null);
});

test("every placement agrees with its preview and can be undone once on that workspace", () => {
  const desktop = updateDesktop(initialDesktop, { type: "workspace", workspace: 3 });
  const start = desktop.spaces[3];
  for (const tile of [0, 1] as const) {
    for (const zone of ["center", "left", "right", "up", "down"] as const) {
      const preview = arrange(start, tile, zone);
      const placed = updateDesktop(desktop, { type: "place", tile, zone });
      const result = placed.spaces[3];
      assert.equal(result.stacked, preview.stacked);
      assert.equal(result.swapped, preview.swapped);
      if (result === start) {
        assert.equal(result.undo, undefined);
        continue;
      }
      assert.equal(result.focused, tile);
      const away = updateDesktop(placed, { type: "workspace", workspace: 4 });
      assert.equal(updateDesktop(away, { type: "undo" }), away);
      const back = updateDesktop(away, { type: "workspace", workspace: 3 });
      const undone = updateDesktop(back, { type: "undo" });
      assert.equal(undone.spaces[3].swapped, false);
      assert.equal(undone.spaces[3].stacked, false);
      assert.equal(updateDesktop(undone, { type: "undo" }), undone);
    }
  }
});

test("vertical placement follows the source and keeps focus changes out of Undo", () => {
  const desktop = updateDesktop(initialDesktop, { type: "workspace", workspace: 3 });
  const stacked = updateDesktop(desktop, { type: "place", tile: 1, zone: "up" });
  assert.equal(directionFromFocus(stacked.spaces[3]), "down");
  const focused = updateDesktop(stacked, { type: "focus", direction: "down" });
  assert.equal(focused.spaces[3].focused, 0);
  assert.equal(directionFromFocus(focused.spaces[3]), "up");
  assert.equal(updateDesktop(focused, { type: "undo" }).spaces[3].stacked, false);
  const event = { altKey: true, ctrlKey: false, metaKey: false, shiftKey: false };
  assert.deepEqual(shortcutAction({ ...event, code: "KeyJ", key: "j" }), {
    type: "focus",
    direction: "down",
  });
  assert.deepEqual(shortcutAction({ ...event, ctrlKey: true, code: "KeyZ", key: "z" }), {
    type: "undo",
  });
  assert.equal(
    shortcutAction({ ...event, ctrlKey: true, shiftKey: true, code: "KeyZ", key: "Z" }),
    undefined,
  );
});

test("a closed or floating window is never a drop target", () => {
  const move = { type: "place", tile: 0, zone: "down" } as const;
  assert.equal(updateDesktop(initialDesktop, move), initialDesktop);
  const floating = updateDesktop(
    updateDesktop(initialDesktop, { type: "workspace", workspace: 4 }),
    { type: "float" },
  );
  assert.equal(updateDesktop(floating, move), floating);
});
