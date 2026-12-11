export const workspaceNumbers = [1, 2, 3, 4] as const;

export type WorkspaceNumber = (typeof workspaceNumbers)[number];
export type Tile = 0 | 1;
type Direction = "left" | "right";

export type Workspace = {
  secondOpen: boolean;
  focused: Tile;
  swapped: boolean;
  floating: [boolean, boolean];
  guideOnRight: boolean;
};

export type Desktop = {
  active: WorkspaceNumber;
  turn: number;
  spaces: Record<WorkspaceNumber, Workspace>;
};

export type DesktopAction =
  | { type: "workspace"; workspace: WorkspaceNumber }
  | { type: "open-notes" | "move-guide" }
  | { type: "select"; tile: Tile }
  | { type: "focus" | "move"; direction: Direction }
  | { type: "float" };

function workspace(secondOpen: boolean): Workspace {
  return { secondOpen, focused: 0, swapped: false, floating: [false, false], guideOnRight: false };
}

export const initialDesktop: Desktop = {
  active: 1,
  turn: 0,
  spaces: {
    1: workspace(false),
    2: workspace(true),
    3: workspace(true),
    4: { ...workspace(true), focused: 1 },
  },
};

export function otherTile(tile: Tile): Tile {
  return tile === 0 ? 1 : 0;
}

export function directionFromFocus(space: Workspace): Direction {
  return (space.focused === 0) !== space.swapped ? "right" : "left";
}

export function adjacentWorkspace(
  current: WorkspaceNumber,
  offset: -1 | 1,
): WorkspaceNumber {
  const count = workspaceNumbers.length;
  return workspaceNumbers[(current - 1 + offset + count) % count];
}

export function updateDesktop(
  desktop: Desktop,
  action: DesktopAction,
): Desktop {
  if (action.type === "workspace") {
    if (action.workspace === desktop.active) return desktop;

    const count = workspaceNumbers.length;
    const distance = action.workspace - desktop.active;
    const shortest =
      Math.abs(distance) > count / 2
        ? distance - Math.sign(distance) * count
        : distance;

    return { ...desktop, active: action.workspace, turn: desktop.turn + shortest };
  }

  const space = desktop.spaces[desktop.active];
  const updated = updateWorkspace(space, action);
  if (updated === space) return desktop;

  return {
    ...desktop,
    spaces: { ...desktop.spaces, [desktop.active]: updated },
  };
}

function updateWorkspace(
  space: Workspace,
  action: Exclude<DesktopAction, { type: "workspace" }>,
): Workspace {
  switch (action.type) {
    case "move-guide":
      return { ...space, guideOnRight: !space.guideOnRight };
    case "open-notes":
      return space.secondOpen
        ? { ...space, secondOpen: false, focused: 0, floating: [space.floating[0], false] }
        : { ...space, secondOpen: true, focused: 1 };
    case "select":
      return action.tile === 0 || space.secondOpen
        ? { ...space, focused: action.tile }
        : space;
    case "focus":
    case "move": {
      if (!space.secondOpen || action.direction !== directionFromFocus(space)) {
        return space;
      }
      if (action.type === "focus") {
        return { ...space, focused: otherTile(space.focused) };
      }
      return space.floating.some(Boolean) ? space : { ...space, swapped: !space.swapped };
    }
    case "float": {
      const floating: Workspace["floating"] = [...space.floating];
      floating[space.focused] = !floating[space.focused];
      return { ...space, floating };
    }
  }
}

export function shortcutAction(
  event: Pick<
    KeyboardEvent,
    "altKey" | "ctrlKey" | "metaKey" | "shiftKey" | "code" | "key"
  >,
): DesktopAction | undefined {
  if (!event.altKey || event.ctrlKey || event.metaKey) return;

  if (!event.shiftKey) {
    const number = workspaceNumbers.find(
      (workspace) => event.key === String(workspace) || event.code === "Digit" + workspace,
    );
    if (number) return { type: "workspace", workspace: number };
  }

  if (event.shiftKey && (event.code === "Space" || event.key === " ")) {
    return { type: "float" };
  }

  const direction =
    event.code === "KeyH" || event.key === "ArrowLeft"
      ? "left"
      : event.code === "KeyL" || event.key === "ArrowRight"
        ? "right"
        : undefined;
  if (direction) return { type: event.shiftKey ? "move" : "focus", direction };
}
