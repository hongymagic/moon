import assert from "node:assert/strict";
import test from "node:test";
import {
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
